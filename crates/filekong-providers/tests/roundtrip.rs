//! Exercises actual protocol servers started by `tests/servers.py`.
use filekong_core::{
    Control, Direction, Error, Job, Profile, Progress, Protocol, RemotePath, Result,
};
use filekong_providers::{Session, Transfer};
use tokio::sync::watch;

/// Runs the same binary round trip against each configured loopback endpoint.
#[tokio::test]
#[ignore = "run with uv run tests/servers.py"]
async fn roundtrip() -> Result<()> {
    for (name, protocol) in [
        ("EXPLICIT", Protocol::Explicit),
        ("IMPLICIT", Protocol::Implicit),
        ("PLAIN", Protocol::Ftp),
        ("SFTP", Protocol::Sftp),
        ("DAV", Protocol::Dav),
        ("DAVS", Protocol::Davs),
        ("S3", Protocol::S3),
    ] {
        eprintln!("Testing {protocol}");
        let port = std::env::var(format!("FILEKONG_{name}"))
            .ok()
            .and_then(|s| s.parse().ok())
            .ok_or(Error::Invalid("Server non avviato"))?;
        let mut p = Profile {
            protocol,
            host: "127.0.0.1".into(),
            port,
            user: "tester".into(),
            ..Default::default()
        };
        if matches!(protocol, Protocol::Explicit | Protocol::Implicit) {
            assert!(
                Session::connect(&p, "fixture").await.is_err(),
                "self-signed certificate trusted without CA"
            );
            p.ca = std::env::var_os("FILEKONG_CA").map(Into::into);
        }
        if matches!(protocol, Protocol::S3 | Protocol::Davs) {
            p.ca = std::env::var_os("FILEKONG_CA").map(Into::into);
            p.bucket = "filekong-test".into();
        }
        if protocol == Protocol::Sftp {
            let Err(Error::Fingerprint(pin)) = Session::connect(&p, "fixture").await else {
                return Err(Error::Invalid("Impronta SSH non richiesta"));
            };
            p.fingerprint = Some("wrong".into());
            assert!(Session::connect(&p, "fixture").await.is_err());
            p.fingerprint = Some(pin);
        }
        let mut session = Session::connect(&p, "fixture").await?;
        let directory = RemotePath::default().child(name)?;
        if protocol != Protocol::S3 {
            session.mkdir(&directory).await?;
        }
        let dir = tempfile::tempdir()?;
        let (_owner, control) = watch::channel(Control::Running);
        let (progress, _) = watch::channel(Progress::default());
        let transfer = Transfer {
            control,
            progress,
            limit: 0,
            replace_local: false,
        };
        for (file, bytes) in [
            (
                "città 01.bin",
                (0..=255u8).cycle().take(400_001).collect::<Vec<_>>(),
            ),
            ("empty.txt", vec![]),
        ] {
            let local = dir.path().join(file);
            std::fs::write(&local, &bytes)?;
            let remote = directory.child(file)?;
            let mut job = Job {
                local,
                remote: remote.clone(),
                profile: p.id(),
                directory: false,
                direction: Direction::Upload,
                size: Some(bytes.len() as u64),
            };
            transfer.run(&mut session, job.clone()).await?;
            assert!(matches!(
                transfer.run(&mut session, job.clone()).await,
                Err(Error::Conflict(_))
            ));
            job.direction = Direction::Download;
            job.local = dir.path().join("out");
            transfer.run(&mut session, job.clone()).await?;
            assert_eq!(std::fs::read(&job.local)?, bytes);
            std::fs::remove_file(&job.local)?;
            session.remove(&remote, false).await?;
        }
        assert!(session.list(&directory).await?.is_empty());
        if !matches!(protocol, Protocol::Dav | Protocol::Davs | Protocol::S3) {
            session.remove(&directory, true).await?;
        }
    }
    Ok(())
}
