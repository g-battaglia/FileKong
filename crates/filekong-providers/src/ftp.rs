//! FTP and both FTPS handshakes share the same binary transfer code.
use crate::provider_error;
use filekong_core::{Entry, Error, Profile, Protocol, RemotePath, Result};
use std::{sync::Arc, time::Duration};
use suppaftp::{
    Mode, Status,
    list::ListParser,
    tokio::{AsyncRustlsConnector, AsyncRustlsFtpStream},
    types::FileType,
};

/// Loads system trust anchors and, optionally, a user-selected private CA.
fn connector(profile: &Profile) -> Result<AsyncRustlsConnector> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    if let Some(path) = &profile.ca {
        let mut input = std::io::BufReader::new(std::fs::File::open(path)?);
        for certificate in rustls_pemfile::certs(&mut input) {
            roots.add(certificate?).map_err(provider_error)?;
        }
    }
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(provider_error)?
    .with_root_certificates(roots)
    .with_no_client_auth();
    Ok(AsyncRustlsConnector::from(
        suppaftp::tokio_rustls::TlsConnector::from(Arc::new(config)),
    ))
}

/// Authenticates only after both encrypted channels are required.
pub(crate) async fn connect(profile: &Profile, password: &str) -> Result<AsyncRustlsFtpStream> {
    if password.contains(['\r', '\n', '\0']) {
        return Err(Error::Invalid("Password FTP non valida"));
    }
    let addr = (profile.host.as_str(), profile.port);
    let mut ftp = if profile.protocol == Protocol::Ftp {
        AsyncRustlsFtpStream::connect(addr)
            .await
            .map_err(provider_error)?
    } else {
        let config = profile.clone();
        let tls = tokio::task::spawn_blocking(move || connector(&config))
            .await
            .map_err(provider_error)??;
        if profile.protocol == Protocol::Implicit {
            let mut stream =
                AsyncRustlsFtpStream::connect_secure_implicit(addr, tls, &profile.host)
                    .await
                    .map_err(provider_error)?;
            // Unlike into_secure, the implicit handshake only secures the control socket.
            for command in ["PBSZ 0", "PROT P"] {
                stream
                    .custom_command(command, &[Status::CommandOk])
                    .await
                    .map_err(provider_error)?;
            }
            stream
        } else {
            AsyncRustlsFtpStream::connect(addr)
                .await
                .map_err(provider_error)?
                .into_secure(tls, &profile.host)
                .await
                .map_err(provider_error)?
        }
    };
    let user = if profile.user.is_empty() {
        "anonymous"
    } else {
        &profile.user
    };
    ftp.login(user, password)
        .await
        .map_err(|_| Error::Invalid("Accesso FTP rifiutato. Controlla utente e password."))?;
    ftp.transfer_type(FileType::Binary)
        .await
        .map_err(provider_error)?;
    // A PASV response must not redirect the data socket to another host.
    ftp.set_passive_nat_workaround(true);
    if profile.active {
        ftp = ftp.active_mode(Duration::from_secs(15));
    } else if profile.host.contains(':') || ftp.feat().await.is_ok_and(|f| f.contains_key("EPSV")) {
        ftp.set_mode(Mode::ExtendedPassive);
    }
    Ok(ftp)
}

/// Parses a complete directory. An unknown line is not evidence that a file is absent.
pub(crate) async fn list(ftp: &mut AsyncRustlsFtpStream, path: &RemotePath) -> Result<Vec<Entry>> {
    ftp.cwd(path.as_str()).await.map_err(provider_error)?;
    let (lines, machine) = match ftp.mlsd(None).await {
        Ok(lines) => (lines, true),
        Err(suppaftp::FtpError::UnexpectedResponse(response))
            if matches!(response.status.code(), 500 | 501 | 502 | 504) =>
        {
            (ftp.list(None).await.map_err(provider_error)?, false)
        }
        Err(e) => return Err(provider_error(e)),
    };
    let mut entries = Vec::with_capacity(lines.len());
    for line in lines {
        if machine
            && line.split_once(' ').is_some_and(|(facts, _)| {
                facts.split(';').any(|f| {
                    f.eq_ignore_ascii_case("type=cdir") || f.eq_ignore_ascii_case("type=pdir")
                })
            })
        {
            continue;
        }
        if !machine && line.starts_with("total ") {
            continue;
        }
        let item = if machine {
            ListParser::parse_mlsd(&line)
        } else {
            ListParser::parse_posix(&line).or_else(|_| ListParser::parse_dos(&line))
        }
        .map_err(|_| Error::Invalid("Formato dell’elenco FTP non riconosciuto"))?;
        if matches!(item.name(), "." | "..") {
            continue;
        }
        entries.push(Entry {
            name: item.name().into(),
            directory: item.is_directory(),
            link: item.is_symlink(),
            size: item.is_file().then_some(item.size() as u64),
            modified: Some(item.modified()),
            mode: None,
        });
    }
    Ok(entries)
}
