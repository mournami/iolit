//! The pinned batch compiler feeds both platform adapters.
use serde_json::json;
use std::{fs, path::Path};
use zapret_core::{Strategy, compiler, nfqws};

#[test]
fn pinned_batches_match_linux_ports_and_arguments() {
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/golden/flowseal-1.10.4");
    let source: serde_json::Value =
        serde_json::from_slice(&fs::read(golden.join("source.json")).unwrap()).unwrap();
    let batches: Vec<_> = source["sources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            let file = s["file"].as_str().unwrap();
            (file, fs::read(golden.join(file)).unwrap())
        })
        .collect();
    let catalog = compiler::compile_catalog(
        batches
            .iter()
            .map(|(name, bytes)| (*name, bytes.as_slice())),
    )
    .unwrap();
    let actual: Vec<_> = catalog
        .iter()
        .map(|s| {
            let p = nfqws::translate(s, "$BUNDLE", "$DATA").unwrap();
            assert_eq!(
                nfqws::nft_rules(&p),
                fs::read_to_string(golden.join("nftables.nft"))
                    .unwrap()
                    .trim()
                    .to_owned()
                    + "\n"
            );
            json!({
                "id": s.id,
                "tcp": p.tcp.iter().map(|r| [*r.start(), *r.end()]).collect::<Vec<_>>(),
                "udp": p.udp.iter().map(|r| [*r.start(), *r.end()]).collect::<Vec<_>>(),
                "arguments": p.arguments,
            })
        })
        .collect();
    let expected: serde_json::Value =
        serde_json::from_slice(&fs::read(golden.join("nfqws-argv.json")).unwrap()).unwrap();
    assert_eq!(actual.len(), 22);
    assert_eq!(json!(actual), expected);
}

fn strategy(args: &[&str]) -> Strategy {
    Strategy {
        id: "test".into(),
        name: "test".into(),
        description: String::new(),
        supported: true,
        arguments: args.iter().map(|s| (*s).into()).collect(),
    }
}

#[test]
fn unsafe_or_unknown_arguments_are_unavailable() {
    for arg in [
        "--wf-raw=any",
        "--config=/etc/test",
        "--user=root",
        "--debug=1",
        "--hostlist=@lists/../secret.txt",
        "--hostlist=@lists/nested/list.txt",
        "--hostlist=/etc/passwd",
        "--dpi-desync-fake-tls=@bin/../file.bin",
        "--dpi-desync-fake-tls=0x0",
        "--dpi-desync-fake-tls=0xGG",
        "--dpi-desync-fake-tls=filename",
        "--new=value",
    ] {
        assert!(
            nfqws::translate(&strategy(&["--wf-tcp=443", arg]), "/bundle", "/data").is_err(),
            "{arg}"
        );
    }
    for filter in [
        "--wf-tcp=0",
        "--wf-tcp=65536",
        "--wf-tcp=443,",
        "--wf-tcp=5-1",
        "--wf-tcp=~443",
        "--wf-tcp=443;drop",
        "--wf-tcp=",
    ] {
        assert!(
            nfqws::translate(
                &strategy(&[filter, "--dpi-desync=fake"]),
                "/bundle",
                "/data"
            )
            .is_err(),
            "{filter}"
        );
    }
    assert!(nfqws::translate(&strategy(&["--dpi-desync=fake"]), "/bundle", "/data").is_err());
    assert!(
        nfqws::translate(
            &strategy(&["--wf-tcp=80", "--wf-tcp=443", "--dpi-desync=fake"]),
            "/bundle",
            "/data"
        )
        .is_err()
    );
}

#[test]
fn user_list_and_binary_payloads_work_with_spaces() {
    let p = nfqws::translate(
        &strategy(&[
            "--wf-tcp=80,443",
            "--hostlist=@lists/list-general-user.txt",
            "--dpi-desync-fake-tls=@bin/tls.bin",
            "--dpi-desync-fake-tls=!",
        ]),
        "/bundle with spaces",
        "/service data",
    )
    .unwrap();
    assert_eq!(
        p.arguments,
        [
            "--hostlist=/service data/user-domains.txt",
            "--dpi-desync-fake-tls=/bundle with spaces/bin/tls.bin",
            "--dpi-desync-fake-tls=!",
        ]
    );
}
