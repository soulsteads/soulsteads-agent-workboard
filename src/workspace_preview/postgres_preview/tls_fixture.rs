//! Test-only native TLS transport proof. The external fixture admits one
//! freshly generated lab CA and a fixed synthetic DNS name/loopback address.
use super::*;
use native_tls::{Certificate, Protocol, TlsConnector};
use postgres::{
    Config, NoTls,
    config::{ChannelBinding, SslMode},
};
use postgres_native_tls::MakeTlsConnector;
use std::net::{IpAddr, Ipv4Addr};

const SERVER_NAME: &str = "workboard-fixture.invalid";
const WRONG_NAME: &str = "wrong-workboard-fixture.invalid";
#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    Valid,
    Expired,
    Reopened,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    mode: Mode,
    port: u16,
    root: std::path::PathBuf,
    instance: String,
    runtime: String,
    owner_secret: String,
    worker_secret: String,
    workspace: String,
}

fn config(f: &Fixture, hostname: &str) -> Config {
    assert!(matches!(hostname, SERVER_NAME | WRONG_NAME));
    let mut config = Config::new();
    config
        .host(hostname)
        .hostaddr(IpAddr::V4(Ipv4Addr::LOCALHOST))
        .port(f.port)
        .user("workboard_runtime")
        .password(&f.runtime)
        .dbname("workboard_contract")
        .connect_timeout(Duration::from_secs(5))
        .ssl_mode(SslMode::Require)
        .channel_binding(ChannelBinding::Require);
    config
}
fn connect(f: &Fixture, hostname: &str, ca_file: &str) -> Result<Client, Error> {
    assert!(matches!(ca_file, "ca.pem" | "wrong-ca.pem"));
    let path = f.root.join(ca_file);
    private_file(&path)?;
    let cert = Certificate::from_pem(&fs::read(path)?).map_err(|_| Error::InvalidStore)?;
    let mut builder = TlsConnector::builder();
    builder
        .disable_built_in_roots(true)
        .add_root_certificate(cert)
        .min_protocol_version(Some(Protocol::Tlsv12));
    // native-tls certificate chain and hostname verification defaults stay on.
    let connector = MakeTlsConnector::new(builder.build().map_err(|_| Error::InvalidStore)?);
    config(f, hostname)
        .connect(connector)
        .map_err(|_| Error::Storage)
}
fn checked_repository(f: &Fixture, instance: Uuid) -> PgRepository {
    let mut client = connect(f, SERVER_NAME, "ca.pem").unwrap();
    let ssl:bool=client.query_one("SELECT ssl AND version IN ('TLSv1.2','TLSv1.3') FROM pg_catalog.pg_stat_ssl WHERE pid=pg_catalog.pg_backend_pid()",&[]).map_err(|_|Error::Storage).unwrap().get(0);
    assert!(ssl, "actual PostgreSQL session must use TLS 1.2+");
    // Config requires SCRAM channel binding; successful authentication is
    // proof that the driver and peer negotiated it, not only TLS encryption.
    PgRepository::new(client, instance).unwrap()
}
fn project_fields() -> ProjectIssueFields {
    ProjectIssueFields {
        kind: crate::model::IssueKind::Story,
        description: "TLS synthetic project detail".into(),
        acceptance_criteria: vec!["verified".into()],
        labels: vec!["fixture".into()],
        estimate: Some(1.5),
        priority: crate::model::Priority::Medium,
        metadata: std::collections::BTreeMap::new(),
    }
}
#[test]
#[ignore = "requires explicit generated-CA isolated fixture via scripts/qualify_workspace_postgres_tls.py"]
fn verified_tls_fixture() {
    let mut input = String::new();
    std::io::stdin()
        .take(4096)
        .read_to_string(&mut input)
        .unwrap();
    let f: Fixture = serde_json::from_str(&input)
        .map_err(|_| Error::InvalidStore)
        .unwrap();
    assert_ne!(unsafe { libc::geteuid() }, 0);
    assert!(
        f.root
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("workboard-pg-tls-")
    );
    assert_eq!(fs::canonicalize(&f.root).unwrap(), f.root);
    safe_directory(&f.root).unwrap();
    assert!(f.runtime.len() == 48 && f.runtime.bytes().all(|b| b.is_ascii_hexdigit()));
    let instance = Uuid::parse_str(&f.instance).unwrap();
    assert_eq!(instance.get_version_num(), 4);
    let workspace = WorkspaceId::parse(&f.workspace).unwrap();
    if matches!(f.mode, Mode::Expired) {
        assert!(matches!(
            connect(&f, SERVER_NAME, "ca.pem"),
            Err(Error::Storage)
        ));
        println!("PASS: expired leaf refused before repository construction");
        return;
    }
    let mut repo = checked_repository(&f, instance);
    let owner = repo.authenticate(&f.owner_secret).unwrap();
    let worker = repo.authenticate(&f.worker_secret).unwrap();
    let scope = repo.select_scope(&owner, workspace).unwrap();
    let work_scope = repo.select_scope(&worker, workspace).unwrap();
    if matches!(f.mode, Mode::Reopened) {
        let items = repo.list_work_items(&scope).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].state, WorkState::Approved);
        let project = repo.select_project(&scope, "TLS").unwrap();
        assert_eq!(
            repo.read_project_issue(&project, items[0].id)
                .unwrap()
                .fields,
            Some(project_fields())
        );
        assert_eq!(repo.work_history(&scope, items[0].id).unwrap().len(), 5);
        println!(
            "PASS: valid TLS restored after expired-certificate refusal; exact history retained"
        );
        return;
    }
    assert!(repo.list_work_items(&scope).unwrap().is_empty());
    let project = repo
        .create_project(
            &scope,
            crate::model::Project {
                key: "TLS".into(),
                name: "Synthetic TLS project".into(),
                description: "verified transport".into(),
            },
        )
        .unwrap();
    let selected = repo.select_project_id(&work_scope, project.id).unwrap();
    let issue = repo
        .create_project_issue(&selected, "synthetic", project_fields())
        .unwrap();
    assert_eq!(issue.key, "TLS-1");
    assert_eq!(issue.state, WorkState::Backlog);
    assert_eq!(issue.fields, Some(project_fields()));
    let id = issue.id;
    let ready = repo.ready_project_issue(&selected, id, 1).unwrap();
    assert_eq!(ready.state, WorkState::Ready);
    let claim = repo.claim_work_item(&work_scope, id, 2, 120).unwrap();
    let evidence = [WorkEvidence {
        reference: "fixture-result".into(),
        summary: "synthetic".into(),
    }];
    let submitted = repo
        .submit_work(&work_scope, &claim, "done", &evidence)
        .unwrap();
    repo.approve_work(&scope, id, submitted, 4, "independent")
        .unwrap();
    assert_eq!(
        repo.read_work_submission(&scope, id, submitted)
            .unwrap()
            .evidence,
        evidence
    );
    assert_eq!(
        repo.read_work_approval(&scope, id, submitted)
            .unwrap()
            .revision,
        5
    );
    assert_eq!(repo.work_history(&scope, id).unwrap().len(), 5);
    assert!(matches!(
        connect(&f, SERVER_NAME, "wrong-ca.pem"),
        Err(Error::Storage)
    ));
    assert!(matches!(
        connect(&f, WRONG_NAME, "ca.pem"),
        Err(Error::Storage)
    ));
    // Deliberate *test-only negative*, not an alternative transport. Server
    // hostnossl rejection must occur before any repository is constructed.
    let mut forbidden = config(&f, SERVER_NAME);
    forbidden
        .ssl_mode(SslMode::Disable)
        .channel_binding(ChannelBinding::Disable);
    let err = forbidden
        .connect(NoTls)
        .err()
        .expect("server must refuse plaintext");
    assert_eq!(
        err.code(),
        Some(&postgres::error::SqlState::INVALID_AUTHORIZATION_SPECIFICATION)
    );
    drop(repo);
    let mut control = checked_repository(&f, instance);
    let fresh = control.authenticate(&f.owner_secret).unwrap();
    let scope = control.select_scope(&fresh, workspace).unwrap();
    assert_eq!(control.list_work_items(&scope).unwrap().len(), 1);
    assert_eq!(
        control.read_work_item(&scope, id).unwrap().state,
        WorkState::Approved
    );
    assert_eq!(control.work_history(&scope, id).unwrap().len(), 5);
    let project = control.select_project(&scope, "TLS").unwrap();
    assert_eq!(
        control.read_project_issue(&project, id).unwrap().fields,
        Some(project_fields())
    );
    println!(
        "PASS: verified TLS + required SCRAM channel binding; real typed project lifecycle; wrong CA/hostname/plaintext denied; positive reconnect unchanged"
    );
}
