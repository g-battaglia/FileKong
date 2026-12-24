//! S3 adapter: directory rows are prefixes, not POSIX directories.
use crate::provider_error;
use filekong_core::{Entry, Error, Profile, RemotePath, Result};
use object_store::{
    ObjectStore, ObjectStoreExt, WriteMultipart,
    aws::{AmazonS3, AmazonS3Builder},
    path::Path,
};
use tokio::io::{AsyncReadExt, DuplexStream};

/// Constructs an HTTPS client with explicit credentials, never ambient cloud settings.
pub(crate) fn connect(profile: &Profile, secret: &str) -> Result<AmazonS3> {
    if profile.bucket.is_empty()
        || profile.region.is_empty()
        || profile.user.is_empty()
        || secret.is_empty()
    {
        return Err(Error::Invalid("Servono bucket, regione e credenziali S3"));
    }
    let mut options = object_store::ClientOptions::new();
    if let Some(ca) = &profile.ca {
        let pem = std::fs::read(ca)?;
        for certificate in
            object_store::Certificate::from_pem_bundle(&pem).map_err(provider_error)?
        {
            options = options.with_root_certificate(certificate);
        }
    }
    let host = if profile.host.contains(':') {
        format!("[{}]", profile.host)
    } else {
        profile.host.clone()
    };
    AmazonS3Builder::new()
        .with_client_options(options)
        .with_copy_if_not_exists(object_store::aws::S3CopyIfNotExists::Multipart)
        .with_endpoint(format!("https://{}:{}", host, profile.port))
        .with_bucket_name(&profile.bucket)
        .with_region(&profile.region)
        .with_access_key_id(&profile.user)
        .with_secret_access_key(secret)
        .build()
        .map_err(provider_error)
}

/// Converts a validated UI path to a raw object key without double encoding.
pub(crate) fn key(path: &RemotePath) -> Result<Path> {
    Path::parse(path.as_str().trim_start_matches('/')).map_err(provider_error)
}

/// Lists direct objects and common prefixes using the store's pagination.
pub(crate) async fn list(client: &AmazonS3, path: &RemotePath) -> Result<Vec<Entry>> {
    let prefix = key(path)?;
    let result = client
        .list_with_delimiter((!path.name().is_empty()).then_some(&prefix))
        .await
        .map_err(provider_error)?;
    let mut entries = Vec::new();
    for dir in result.common_prefixes {
        if let Some(name) = dir.filename() {
            entries.push(Entry {
                name: name.into(),
                directory: true,
                ..Default::default()
            });
        }
    }
    for file in result.objects {
        if let Some(name) = file.location.filename() {
            entries.push(Entry {
                name: name.into(),
                size: Some(file.size),
                modified: Some(file.last_modified.into()),
                ..Default::default()
            });
        }
    }
    Ok(entries)
}

/// Limits outstanding parts and aborts a short or failed upload before publishing it.
pub(crate) async fn upload(
    client: &AmazonS3,
    path: &RemotePath,
    mut input: DuplexStream,
    size: u64,
) -> Result<()> {
    let key = key(path)?;
    if size == 0 {
        client
            .put(&key, Vec::new().into())
            .await
            .map_err(provider_error)?;
        return Ok(());
    }
    let mut multipart =
        WriteMultipart::new(client.put_multipart(&key).await.map_err(provider_error)?);
    let result = async {
        let mut buffer = vec![0; 128 * 1024];
        let mut written = 0;
        loop {
            let count = input.read(&mut buffer).await?;
            if count == 0 {
                break;
            }
            multipart
                .wait_for_capacity(2)
                .await
                .map_err(provider_error)?;
            multipart.write(&buffer[..count]);
            written += count as u64;
        }
        if written != size {
            return Err(Error::Invalid("Trasferimento S3 incompleto"));
        }
        Ok(())
    }
    .await;
    if let Err(error) = result {
        let _ = multipart.abort().await;
        return Err(error);
    }
    multipart.finish().await.map_err(provider_error)?;
    Ok(())
}
