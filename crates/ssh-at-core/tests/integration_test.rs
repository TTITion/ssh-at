use std::fs;
use tempfile::TempDir;

#[test]
fn include_directive_never_reads_local_file() {
    let dir = TempDir::new().unwrap();
    let included = dir.path().join("included.config");
    fs::write(
        &included,
        "Host leaked\n  HostName leaked.example.com\n  User leaked\n",
    )
    .unwrap();

    let content = format!("Include {}\n", included.display());

    let simple = ssh_at_core::config::simple_parser::parse_ssh_config(&content).unwrap();
    assert!(simple.hosts.is_empty(), "Include must not add hosts");
    assert!(
        simple.global_options.is_empty(),
        "Include must not add global options"
    );

    let pest = ssh_at_core::config::parser::parse_ssh_config(&content).unwrap();
    assert!(pest.hosts.is_empty(), "Include must not add hosts (pest parser)");
    assert!(
        pest.global_options.is_empty(),
        "Include must not add global options (pest parser)"
    );
}
