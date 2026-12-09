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
                nfqws::nft_rules(&p, &[]),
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

/// Flowseal 2.0 (zapret2): the catalog that `golden.rs` checks against the
/// .bat files, translated for nfqws2. The expected arguments were derived
/// separately (Python) from `strategies.json`; the packet limits are zapret2's
/// defaults.
#[test]
fn flowseal_2_matches_nfqws2_ports_and_arguments() {
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/golden/flowseal-2.0.0");
    let catalog: Vec<Strategy> =
        serde_json::from_slice(&fs::read(golden.join("strategies.json")).unwrap()).unwrap();
    let rules = fs::read_to_string(golden.join("nftables.nft")).unwrap();
    let actual: Vec<_> = catalog
        .iter()
        .map(|s| {
            let p = nfqws::translate(s, "$BUNDLE", "$DATA").unwrap();
            assert!(p.zapret2, "{}", s.id);
            assert_eq!(p.engine(), "nfqws2");
            assert_eq!(nfqws::nft_rules(&p, &[]), rules, "{}", s.id);
            json!({
                "id": s.id,
                "tcp": p.tcp.iter().map(|r| [*r.start(), *r.end()]).collect::<Vec<_>>(),
                "udp": p.udp.iter().map(|r| [*r.start(), *r.end()]).collect::<Vec<_>>(),
                "arguments": p.arguments,
            })
        })
        .collect();
    let expected: serde_json::Value =
        serde_json::from_slice(&fs::read(golden.join("nfqws2-argv.json")).unwrap()).unwrap();
    assert_eq!(actual.len(), 24);
    assert_eq!(json!(actual), expected);
}

#[test]
fn zapret2_files_stay_in_the_bundle_and_zapret_options_are_refused() {
    let lua = |args: &[&str]| {
        let mut all = vec!["--wf-tcp-out=443", "--lua-desync=fake"];
        all.extend_from_slice(args);
        nfqws::translate(&strategy(&all), "/bundle", "/data")
    };
    for arg in [
        "--lua-init=@lua/../x.lua",
        "--lua-init=@/etc/x.lua",
        "--lua-init=@bin/x.lua",
        "--blob=x:@bin/../y.bin",
        "--blob=x:0x0",
        "--blob=x:/etc/passwd",
        "--blob=../x:0x00",
        "--lua-desync=fake:blob=@/etc/passwd",
        "--payload=@x",
        "--dpi-desync=fake",
        "--wf-tcp=443",
        "--user=root",
        "--debug=1",
        "--chdir=/",
        "--writable=/tmp",
    ] {
        assert!(lua(&[arg]).is_err(), "{arg}");
    }
    let p = lua(&[
        "--wf-tcp-empty=1",
        "--lua-init=@@lua/zapret-lib.lua",
        "--lua-init=zero256=string.rep(string.char(0),256)",
        "--blob=zero4:0x00000000",
        "--blob=tls:@bin/tls.bin",
    ])
    .unwrap();
    assert_eq!(p.tcp, vec![443..=443]);
    assert_eq!(
        p.arguments,
        [
            "--lua-desync=fake",
            "--lua-init=@/bundle/lua/zapret-lib.lua",
            "--lua-init=zero256=string.rep(string.char(0),256)",
            "--blob=zero4:0x00000000",
            "--blob=tls:@/bundle/bin/tls.bin",
        ]
    );
    assert_eq!(p.fwmark_option(), "--fwmark=0x40000000");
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

#[test]
fn vpn_interfaces_are_left_out_of_the_queue() {
    let golden =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/golden/flowseal-2.0.0");
    let catalog: Vec<Strategy> =
        serde_json::from_slice(&fs::read(golden.join("strategies.json")).unwrap()).unwrap();
    let p = nfqws::translate(&catalog[0], "$BUNDLE", "$DATA").unwrap();
    let tunnels = ["wg0".to_owned(), "tun0".to_owned(), "bad\"name".to_owned()];
    let rules = nfqws::nft_rules(&p, &tunnels);
    let queued: Vec<_> = rules.lines().filter(|l| l.contains("queue num")).collect();
    assert_eq!(queued.len(), 5);
    for line in queued {
        let skip = if line.contains(" postrouting ") {
            "oifname != { \"wg0\", \"tun0\" } meta mark"
        } else {
            "iifname != { \"wg0\", \"tun0\" } meta mark"
        };
        assert!(line.contains(skip), "{line}");
        assert!(!line.contains("bad"), "{line}");
    }
}

#[test]
fn iptables_rules_follow_the_nft_capture() {
    let profile = nfqws::Profile {
        tcp: vec![80..=80, 443..=443, 1024..=65535],
        udp: (1..=10).map(|p| p * 1000..=p * 1000 + 5).collect(),
        arguments: Vec::new(),
        zapret2: true,
        tcp_every: Vec::new(),
    };
    let rules: Vec<String> = nfqws::iptables_rules(&profile, &["wg0".into(), "bad name".into()])
        .into_iter()
        .map(|r| r.join(" "))
        .collect();
    assert_eq!(rules[0], "-t mangle -N IOLIT_POST");
    assert!(rules.contains(&"-t mangle -A IOLIT_POST -o wg0 -j RETURN".to_owned()));
    assert!(!rules.iter().any(|r| r.contains("bad")));
    // Jumps come last, once the chains are complete.
    assert_eq!(
        rules[rules.len() - 2..],
        [
            "-t mangle -I POSTROUTING -j IOLIT_POST",
            "-t mangle -I PREROUTING -j IOLIT_PRE"
        ]
    );
    let tcp_out = rules
        .iter()
        .find(|r| r.contains("-p tcp") && r.contains("IOLIT_POST"))
        .unwrap();
    assert!(tcp_out.contains("--dports 80,443,1024:65535"));
    assert!(tcp_out.contains("--connbytes-dir original --connbytes-mode packets --connbytes 1:20"));
    assert!(tcp_out.ends_with("-j NFQUEUE --queue-num 200 --queue-bypass"));
    // Ten UDP ranges take 20 multiport slots: two rules per direction.
    let udp: Vec<_> = rules.iter().filter(|r| r.contains("-p udp")).collect();
    assert_eq!(udp.len(), 4);
    assert!(
        udp.iter()
            .all(|r| r.contains("--connbytes 1:5") || r.contains("--connbytes 1:3"))
    );
    let teardown: Vec<String> = nfqws::iptables_teardown()
        .into_iter()
        .map(|r| r.join(" "))
        .collect();
    assert_eq!(teardown[0], "-t mangle -D POSTROUTING -j IOLIT_POST");
    assert_eq!(teardown.last().unwrap(), "-t mangle -X IOLIT_PRE");
}

/// `wssize_compensate` rewrites every ACK of a connection: with only the first
/// packets queued, video arrived hundreds of times slower on Linux.
#[test]
fn window_compensation_queues_every_outgoing_packet_of_its_ports() {
    let compile = |extra: &[&str]| {
        let mut args = vec!["--wf-tcp-out=80,443,8443", "--lua-desync=multisplit:pos=1"];
        args.extend_from_slice(extra);
        nfqws::translate(&strategy(&args), "$BUNDLE", "$DATA").unwrap()
    };
    let video = compile(&[
        "--new",
        "--filter-tcp=443",
        "--lua-desync=wssize_compensate",
        "--lua-desync=wssize:wsize=1:scale=1",
    ]);
    assert_eq!(video.tcp_every, vec![443..=443; 1]);
    let rules = nfqws::nft_rules(&video, &["wg0".into()]);
    let queued: Vec<_> = rules.lines().filter(|l| l.contains("queue num")).collect();
    assert_eq!(
        queued[0],
        "add rule inet iolit postrouting oifname != { \"wg0\" } meta mark & 0x40000000 == 0 \
         tcp dport { 443 } ct direction original counter queue num 200 bypass"
    );
    assert!(queued[1].contains("ct original packets 1-20"), "{rules}");
    let iptables: Vec<String> = nfqws::iptables_rules(&video, &[])
        .into_iter()
        .map(|r| r.join(" "))
        .collect();
    let every = iptables
        .iter()
        .position(|r| r.contains("--dports 443 -j NFQUEUE"))
        .unwrap();
    let limited = iptables
        .iter()
        .position(|r| r.contains("--connbytes 1:20"))
        .unwrap();
    assert!(every < limited, "{iptables:?}");

    // Plain wssize stops by itself at the first data packet.
    let plain = compile(&[
        "--new",
        "--filter-tcp=443",
        "--lua-desync=wssize:wsize=1:scale=6",
    ]);
    assert!(plain.tcp_every.is_empty());
    assert!(!nfqws::nft_rules(&plain, &[]).contains("original counter"));
}

#[test]
fn macos_leaves_out_the_reset_it_cannot_deliver() {
    let mut p = nfqws::translate(
        &strategy(&[
            "--wf-tcp-out=443",
            "--lua-desync=wssize_first_retry",
            "--lua-desync=wssize_compensate",
            "--lua-desync=wssize:wsize=1:scale=1",
        ]),
        "$BUNDLE",
        "$DATA",
    )
    .unwrap();
    nfqws::without_client_reset(&mut p);
    assert_eq!(
        p.arguments,
        [
            "--lua-desync=wssize_compensate",
            "--lua-desync=wssize:wsize=1:scale=1"
        ]
    );
}

#[test]
fn pf_rules_log_the_uplink_ports_and_skip_the_local_network() {
    let profile = nfqws::translate(
        &strategy(&[
            "--wf-tcp-out=80,443,2053-2096",
            "--wf-udp-out=443",
            "--lua-desync=fake",
        ]),
        "/bundle",
        "/data",
    )
    .unwrap();
    let rules = nfqws::pf_rules(&profile, "pflog9", "en0").unwrap();
    assert!(
        rules.starts_with("table <iolit-local> const { 10.0.0.0/8, "),
        "{rules}"
    );
    assert!(rules.contains(
        "block out log (all, to pflog9) quick on en0 proto tcp from any to ! <iolit-local> port { 80 443 2053:2096 } no state\n"
    ), "{rules}");
    assert!(rules.contains("proto udp from any to ! <iolit-local> port { 443 } no state"));
    assert!(nfqws::pf_rules(&profile, "pflog9", "en0; pass all").is_none());
}
