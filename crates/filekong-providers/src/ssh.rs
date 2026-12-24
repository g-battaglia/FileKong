//! SFTP subsystem with SSH host verification before authentication.
use crate::provider_error;
use filekong_core::{Entry, Error, Profile, Result};
use russh::{
    client,
    keys::{self, HashAlg, PrivateKeyWithHashAlg, PublicKeyOrCertificate},
};
use russh_sftp::client::SftpSession;
use std::{
    sync::{Arc, OnceLock},
    time::Duration,
};

/// Distinguishes a new key from a changed key even when the handshake aborts.
struct HostCheck {
    /// Host and optional previously confirmed fingerprint.
    profile: Profile,
    /// Failure passed back to the connection dialog.
    rejected: Arc<OnceLock<Error>>,
}
impl client::Handler for HostCheck {
    type Error = russh::Error;
    /// Neither a changed system key nor a changed app pin can be accepted here.
    async fn check_server_key(
        &mut self,
        identity: &PublicKeyOrCertificate,
    ) -> std::result::Result<bool, Self::Error> {
        let key = identity.public_key();
        let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();
        let known =
            keys::known_hosts::check_known_hosts(&self.profile.host, self.profile.port, &key);
        let pin = self.profile.fingerprint.as_ref();
        let reason = if known.is_err() || pin.is_some_and(|previous| *previous != fingerprint) {
            Error::Invalid(
                "Chiave SSH diversa o known_hosts illeggibile. Verifica il server prima di riprovare.",
            )
        } else if pin.is_some() || matches!(known, Ok(true)) {
            return Ok(true);
        } else {
            Error::Fingerprint(fingerprint)
        };
        let _ = self.rejected.set(reason);
        Ok(false)
    }
}

/// Opens the SFTP channel using a private key, password or local agent.
pub(crate) async fn connect(profile: &Profile, password: &str) -> Result<SftpSession> {
    let rejected = Arc::new(OnceLock::new());
    let handler = HostCheck {
        profile: profile.clone(),
        rejected: rejected.clone(),
    };
    let mut config = client::Config::default();
    config.keepalive_interval = Some(Duration::from_secs(30));
    let mut ssh = match client::connect(
        Arc::new(config),
        (profile.host.as_str(), profile.port),
        handler,
    )
    .await
    {
        Ok(ssh) => ssh,
        Err(error) => {
            return Err(match rejected.get() {
                Some(Error::Fingerprint(pin)) => Error::Fingerprint(pin.clone()),
                Some(reason) => provider_error(reason),
                None => provider_error(error),
            });
        }
    };
    let user = profile.user.as_str();
    let accepted = if let Some(file) = profile.key.clone() {
        let pass = (!password.is_empty()).then(|| password.to_owned());
        let private =
            tokio::task::spawn_blocking(move || keys::load_secret_key(file, pass.as_deref()))
                .await
                .map_err(provider_error)?
                .map_err(|_| Error::Invalid("Chiave privata o passphrase non valida"))?;
        let hash = ssh
            .best_supported_rsa_hash()
            .await
            .map_err(provider_error)?
            .flatten();
        ssh.authenticate_publickey(user, PrivateKeyWithHashAlg::new(Arc::new(private), hash))
            .await
            .map_err(provider_error)?
            .success()
    } else if !password.is_empty() {
        ssh.authenticate_password(user, password)
            .await
            .map_err(provider_error)?
            .success()
    } else {
        agent_login(&mut ssh, user).await?
    };
    if !accepted {
        return Err(Error::Invalid("Autenticazione SSH rifiutata"));
    }
    let channel = ssh.channel_open_session().await.map_err(provider_error)?;
    channel
        .request_subsystem(true, "sftp")
        .await
        .map_err(provider_error)?;
    SftpSession::new(channel.into_stream())
        .await
        .map_err(provider_error)
}

/// Requests signatures from the agent without copying private key material.
async fn agent_login(ssh: &mut client::Handle<HostCheck>, user: &str) -> Result<bool> {
    let mut agent = keys::agent::client::AgentClient::connect_env()
        .await
        .map_err(|_| {
            Error::Invalid("Agente SSH non disponibile: scegli una chiave o inserisci la password")
        })?;
    let hash = ssh
        .best_supported_rsa_hash()
        .await
        .map_err(provider_error)?
        .flatten();
    for identity in agent.request_identities().await.map_err(provider_error)? {
        let key = identity.public_key().into_owned();
        if ssh
            .authenticate_publickey_with(user, key, hash, &mut agent)
            .await
            .map_err(provider_error)?
            .success()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Lists without following directory symlinks.
pub(crate) async fn list(ssh: &SftpSession, path: &str) -> Result<Vec<Entry>> {
    let files = ssh.read_dir(path).await.map_err(provider_error)?;
    Ok(files
        .map(|item| {
            let m = item.metadata();
            Entry {
                name: item.file_name(),
                directory: m.is_dir(),
                link: m.is_symlink(),
                size: m.size,
                modified: m.modified().ok(),
                mode: m.permissions.map(|bits| bits & 0o7777),
            }
        })
        .collect())
}
