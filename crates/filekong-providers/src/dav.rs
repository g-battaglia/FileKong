//! `WebDAV` uses one origin; never forward credentials to a redirect target.
use crate::provider_error;
use filekong_core::{Entry, Error, Profile, Protocol, RemotePath, Result};
use reqwest::{Client, Method, RequestBuilder, Response};
use std::time::Duration;
use url::Url;

/// Authenticated DAV endpoint without credentials embedded in URLs.
pub(crate) struct Dav {
    /// HTTP connection pool.
    client: Client,
    /// Validated authority.
    origin: Url,
    /// Basic authentication username.
    user: String,
    /// Session-only secret.
    secret: String,
}

impl Dav {
    /// Disables redirects and limits idle reads, not the total transfer duration.
    pub(crate) fn new(profile: &Profile, secret: &str) -> Result<Self> {
        let mut origin = Url::parse(if profile.protocol == Protocol::Davs {
            "https://localhost"
        } else {
            "http://localhost"
        })
        .map_err(provider_error)?;
        let host = if profile.host.contains(':') {
            format!("[{}]", profile.host)
        } else {
            profile.host.clone()
        };
        origin.set_host(Some(&host)).map_err(provider_error)?;
        origin
            .set_port(Some(profile.port))
            .map_err(|_| Error::Invalid("Porta non valida"))?;
        let mut builder = Client::builder();
        if let Some(ca) = &profile.ca {
            let pem = std::fs::read(ca)?;
            builder = builder.tls_certs_merge(
                reqwest::Certificate::from_pem_bundle(&pem).map_err(provider_error)?,
            );
        }
        let client = builder
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(provider_error)?;
        Ok(Self {
            client,
            origin,
            user: profile.user.clone(),
            secret: secret.to_owned(),
        })
    }
    /// Encodes names as path segments rather than interpreting them as URLs.
    fn url(&self, path: &RemotePath) -> Url {
        let mut url = self.origin.clone();
        // set_path preserves existing percent escapes; remote names are already decoded.
        url.set_path(&path.as_str().replace('%', "%25"));
        url
    }
    /// Creates an authenticated request only for the configured host.
    pub(crate) fn request(&self, verb: &str, path: &RemotePath) -> Result<RequestBuilder> {
        let mut request = self.client.request(
            Method::from_bytes(verb.as_bytes()).map_err(provider_error)?,
            self.url(path),
        );
        if !self.user.is_empty() {
            request = request.basic_auth(&self.user, Some(&self.secret));
        }
        Ok(request)
    }
    /// Rejects redirects, partial failure and HTTP errors instead of treating them as success.
    pub(crate) async fn send(request: RequestBuilder) -> Result<Response> {
        let response = request
            .send()
            .await
            .map_err(|e| provider_error(e.without_url()))?;
        if !response.status().is_success() {
            return Err(Error::Provider(format!("WebDAV: {}", response.status())));
        }
        Ok(response)
    }
    /// Runs a single resource mutation, prohibiting replacement on MOVE.
    pub(crate) async fn change(
        &self,
        method: &str,
        path: &RemotePath,
        to: Option<&RemotePath>,
    ) -> Result<()> {
        let mut request = self.request(method, path)?;
        if let Some(dest) = to {
            request = request
                .header("Destination", self.url(dest).as_str())
                .header("Overwrite", "F");
        }
        if Self::send(request).await?.status().as_u16() == 207 {
            return Err(Error::Invalid(
                "Operazione WebDAV parziale: aggiorna l’elenco",
            ));
        }
        Ok(())
    }
    /// Requests one level of metadata, bounding XML size before parsing.
    pub(crate) async fn list(&self, path: &RemotePath) -> Result<Vec<Entry>> {
        let mut url = self.url(path);
        url.path_segments_mut()
            .map_err(|_| Error::Invalid("Percorso WebDAV non valido"))?
            .pop_if_empty()
            .push("");
        let mut request=self.request("PROPFIND",path)?.header("Depth","1").header("Content-Type","application/xml").body(r#"<d:propfind xmlns:d="DAV:"><d:prop><d:resourcetype/><d:getcontentlength/><d:getlastmodified/></d:prop></d:propfind>"#).build().map_err(provider_error)?;
        *request.url_mut() = url.clone();
        let mut response = self
            .client
            .execute(request)
            .await
            .map_err(|e| provider_error(e.without_url()))?;
        if response.status().as_u16() != 207 {
            return Err(Error::Provider(format!("WebDAV: {}", response.status())));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(provider_error)? {
            if body.len() + chunk.len() > 64 * 1024 * 1024 {
                return Err(Error::Invalid("Elenco WebDAV troppo grande"));
            }
            body.extend_from_slice(&chunk);
        }
        parse(&body, &url, path)
    }
}

/// Only accepts direct children of the requested folder on the same origin.
fn parse(body: &[u8], base: &Url, path: &RemotePath) -> Result<Vec<Entry>> {
    let xml = std::str::from_utf8(body).map_err(provider_error)?;
    let doc = roxmltree::Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            nodes_limit: 2_000_000,
            ..Default::default()
        },
    )
    .map_err(provider_error)?;
    let mut entries = Vec::new();
    for resource in doc
        .descendants()
        .filter(|node| node.has_tag_name(("DAV:", "response")))
    {
        let text = |name: &str| {
            resource
                .descendants()
                .find(|n| n.has_tag_name(("DAV:", name)))
                .and_then(|n| n.text())
        };
        let href = base
            .join(text("href").ok_or(Error::Invalid("Risorsa senza indirizzo"))?)
            .map_err(provider_error)?;
        let decoded = percent_encoding::percent_decode_str(href.path())
            .decode_utf8()
            .map_err(provider_error)?;
        let child = RemotePath::try_from(decoded.into_owned())?;
        if child == *path {
            continue;
        }
        if href.origin() != base.origin() || child.parent() != *path {
            return Err(Error::Invalid("Risorsa fuori dalla cartella WebDAV"));
        }
        entries.push(Entry {
            name: child.name().into(),
            directory: resource
                .descendants()
                .any(|n| n.has_tag_name(("DAV:", "collection"))),
            size: text("getcontentlength").and_then(|n| n.parse().ok()),
            modified: text("getlastmodified").and_then(|s| httpdate::parse_http_date(s).ok()),
            ..Default::default()
        });
    }
    Ok(entries)
}
