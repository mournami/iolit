//! Automatic switching (experimental): a zapret2 strategy whose profiles try
//! the techniques of other strategies for a site where their own stop working.
//!
//! zapret2's `circular` orchestrator (`lua/zapret-auto.lua` of the pinned
//! zapret2 release) keeps a counter per host: retransmitted requests, a reset
//! from the network or a DPI redirect count as failures, and after `fails` of
//! them it moves that host to the next numbered technique. Other hosts keep
//! theirs. State lives in the engine process and starts over when it restarts.
//!
//! The base strategy's technique stays number 1, so a site that works keeps
//! exactly what the user chose. A profile gets more numbers only from
//! strategies with a profile of the same filters (Flowseal names them and
//! keeps the filters the same) and a different technique.
//!
//! On Windows winws2 diverts only outgoing packets of the strategy's ports
//! (and incoming SYN+ACK, FIN and RST). There a rotated strategy also takes
//! the replies of HTTP and HTTPS, so circular can see a site load, and UDP
//! profiles keep their technique: without the replies every UDP flow would
//! look blocked.
use crate::{
    Strategy,
    composite::{merge_globals, profiles, template_name},
    strategy::{WindowsEngine, windows_engine},
};

/// zapret2's automation library inside the runtime's `lua/`.
pub const LUA: &str = "zapret-auto.lua";
/// Techniques per profile, the base's included.
pub const MAX_TECHNIQUES: usize = 4;
/// The replies winws2 diverts for circular on Windows.
pub const WINDOWS_REPLIES: &str = "--wf-tcp-in=80,443";

/// Where the rotated strategy runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    /// nfqws2: the capture rules pass the first replies of every flow.
    Linux,
    /// winws2: only TCP profiles rotate, with [`WINDOWS_REPLIES`].
    Windows,
}

impl Platform {
    /// The platform this program was built for.
    pub const fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

/// Whether a profile with these filters may rotate on `platform`.
fn rotates(filters: &[String], platform: Platform) -> bool {
    platform == Platform::Linux
        || (filters.iter().any(|a| a.starts_with("--filter-tcp="))
            && !filters.iter().any(|a| a.starts_with("--filter-udp=")))
}

const ACTIONS: [&str; 4] = ["--payload=", "--in-range=", "--out-range=", "--lua-desync="];

fn action(arg: &str) -> bool {
    ACTIONS.iter().any(|p| arg.starts_with(p))
}

/// A profile's filters and its technique, or `None` when the two are mixed
/// or the profile already orchestrates.
fn split(profile: &[String]) -> Option<(Vec<String>, Vec<String>)> {
    let first = profile
        .iter()
        .position(|a| action(a))
        .unwrap_or(profile.len());
    let (filters, technique) = profile.split_at(first);
    if technique.iter().any(|a| !action(a))
        || technique
            .iter()
            .any(|a| a.contains(":strategy=") || a.starts_with("--lua-desync=circular"))
    {
        return None;
    }
    Some((filters.to_vec(), technique.to_vec()))
}

/// The technique as number `n`: the defaults restored first, so the filters
/// one technique leaves set never reach the next.
fn numbered(technique: &[String], n: usize) -> Vec<String> {
    let mut out = vec![
        "--payload=all".to_owned(),
        "--in-range=x".to_owned(),
        "--out-range=a".to_owned(),
    ];
    for arg in technique {
        out.push(match arg.strip_prefix("--lua-desync=") {
            Some(call) if call.contains(':') => format!("{arg}:strategy={n}"),
            Some(_) => format!("{arg}:strategy={n}"),
            None => arg.clone(),
        });
    }
    out
}

/// The `--lua-init` option that loads [`LUA`] from a bundle.
pub const LUA_INIT: &str = "--lua-init=@@lua/zapret-auto.lua";

/// `base` with the techniques of the strategies that follow it in the
/// catalog, wrapping around, so different choices get different fallbacks.
/// The composite is never a donor.
pub fn from_catalog(base: &Strategy, catalog: &[Strategy], platform: Platform) -> Option<Strategy> {
    let usable: Vec<&Strategy> = catalog
        .iter()
        .filter(|s| s.supported && s.id != crate::composite::ID)
        .collect();
    let next = usable
        .iter()
        .position(|s| s.id == base.id)
        .map_or(0, |i| i + 1);
    let others: Vec<&Strategy> = usable[next..]
        .iter()
        .chain(&usable[..next])
        .copied()
        .filter(|s| s.id != base.id)
        .collect();
    rotate(base, &others, LUA_INIT, platform)
}

/// `base` with the techniques of `others` (in their order) as fallbacks, or
/// `None` when nothing would change. `lua_init` loads [`LUA`].
pub fn rotate(
    base: &Strategy,
    others: &[&Strategy],
    lua_init: &str,
    platform: Platform,
) -> Option<Strategy> {
    if windows_engine(base) != WindowsEngine::Winws2 {
        return None;
    }
    let (mut header, base_profiles) = profiles(base);
    // Donors whose global options (blobs, scripts) fit next to the base's.
    let mut donors = Vec::new();
    for other in others {
        if other.id == base.id || windows_engine(other) != WindowsEngine::Winws2 {
            continue;
        }
        let (theirs, their_profiles) = profiles(other);
        if let Some(merged) = merge_globals(&header, &theirs) {
            donors.push((merged, their_profiles));
        }
    }
    let mut changed = false;
    let mut result = Vec::new();
    for profile in base_profiles {
        let Some((filters, own)) = split(&profile).filter(|(f, t)| {
            template_name(&profile).is_none() && !t.is_empty() && rotates(f, platform)
        }) else {
            result.push(profile);
            continue;
        };
        let mut techniques = vec![own];
        for (merged, their_profiles) in &donors {
            if techniques.len() == MAX_TECHNIQUES {
                break;
            }
            let Some((_, theirs)) = their_profiles
                .iter()
                .filter_map(|p| split(p))
                .find(|(f, t)| *f == filters && !t.is_empty())
            else {
                continue;
            };
            if techniques.contains(&theirs) {
                continue;
            }
            // Fits the base, but maybe not an earlier donor's options.
            if let Some(next) = merge_globals(&header, merged) {
                techniques.push(theirs);
                header = next;
            }
        }
        if techniques.len() == 1 {
            result.push(profile);
            continue;
        }
        changed = true;
        let mut rotated = filters;
        // circular needs the start of the replies to see resets and redirects.
        rotated.extend(
            [
                "--payload=all",
                "--in-range=-s5556",
                "--out-range=a",
                "--lua-desync=circular",
            ]
            .map(str::to_owned),
        );
        for (i, technique) in techniques.iter().enumerate() {
            rotated.extend(numbered(technique, i + 1));
        }
        result.push(rotated);
    }
    if !changed {
        return None;
    }
    if !header.iter().any(|a| a == lua_init) {
        header.push(lua_init.to_owned());
    }
    if platform == Platform::Windows && !header.iter().any(|a| a.starts_with("--wf-tcp-in=")) {
        header.push(WINDOWS_REPLIES.to_owned());
    }
    let mut arguments = header;
    for (i, profile) in result.into_iter().enumerate() {
        if i > 0 {
            arguments.push("--new".into());
        }
        arguments.extend(profile);
    }
    Some(Strategy {
        arguments,
        ..base.clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strategy(id: &str, args: &str) -> Strategy {
        Strategy {
            id: id.into(),
            name: id.into(),
            description: String::new(),
            supported: true,
            arguments: args.split(' ').map(str::to_owned).collect(),
        }
    }
    const INIT: &str = LUA_INIT;

    #[test]
    fn numbers_the_techniques_of_matching_profiles() {
        let base = strategy(
            "a",
            "--lua-init=@@lua/zapret-lib.lua --new --name=YT --filter-tcp=443 --hostlist=@lists/g.txt --payload=tls_client_hello --lua-desync=multisplit:pos=1 --new --name=Voice --filter-udp=50000 --lua-desync=fake:blob=x",
        );
        let other = strategy(
            "b",
            "--lua-init=@@lua/zapret-lib.lua --blob=b:@bin/b.bin --new --name=YT --filter-tcp=443 --hostlist=@lists/g.txt --payload=tls_client_hello --lua-desync=fake:blob=b --lua-desync=fakedsplit --new --name=Voice --filter-udp=50000 --lua-desync=fake:blob=x",
        );
        let rotated = rotate(&base, &[&other], INIT, Platform::Linux).unwrap();
        let text = rotated.arguments.join(" ");
        assert!(text.starts_with("--lua-init=@@lua/zapret-lib.lua --blob=b:@bin/b.bin --lua-init=@@lua/zapret-auto.lua --new"));
        assert!(text.contains(
            "--name=YT --filter-tcp=443 --hostlist=@lists/g.txt --payload=all --in-range=-s5556 --out-range=a --lua-desync=circular \
             --payload=all --in-range=x --out-range=a --payload=tls_client_hello --lua-desync=multisplit:pos=1:strategy=1 \
             --payload=all --in-range=x --out-range=a --payload=tls_client_hello --lua-desync=fake:blob=b:strategy=2 --lua-desync=fakedsplit:strategy=2"
        ), "{text}");
        // The same technique everywhere: the profile is left alone.
        assert!(text.ends_with("--new --name=Voice --filter-udp=50000 --lua-desync=fake:blob=x"));
        assert_eq!(rotated.id, "a");
    }

    #[test]
    fn takes_the_strategies_after_the_base_first() {
        let make = |id: &str| {
            strategy(
                id,
                &format!("--lua-init=@@lua/l.lua --new --filter-tcp=443 --lua-desync={id}"),
            )
        };
        let catalog: Vec<Strategy> = ["a", "b", "c", "d", "e", "f"].map(make).into();
        let text = from_catalog(&catalog[4], &catalog, Platform::Linux)
            .unwrap()
            .arguments
            .join(" ");
        assert!(text.contains("e:strategy=1"), "{text}");
        assert!(
            text.contains("f:strategy=2")
                && text.contains("a:strategy=3")
                && text.contains("b:strategy=4"),
            "{text}"
        );
        assert!(!text.contains("c:strategy"), "{text}");
    }

    #[test]
    fn leaves_strategies_alone_when_nothing_differs() {
        let base = strategy(
            "a",
            "--lua-init=@@lua/l.lua --new --filter-tcp=443 --lua-desync=fake",
        );
        assert!(rotate(&base, &[&base.clone()], INIT, Platform::Linux).is_none());
        let winws = strategy("w", "--wf-tcp=443 --dpi-desync=fake");
        assert!(rotate(&winws, &[&base], INIT, Platform::Linux).is_none());
    }

    #[test]
    fn caps_the_techniques_and_skips_clashing_blobs() {
        let make = |id: &str, desync: &str| {
            strategy(
                id,
                &format!("--lua-init=@@lua/l.lua --new --filter-tcp=443 --lua-desync={desync}"),
            )
        };
        let base = make("a", "t1");
        let others: Vec<Strategy> = (2..=6)
            .map(|i| make(&format!("s{i}"), &format!("t{i}")))
            .collect();
        let clash = strategy(
            "c",
            "--lua-init=@@lua/l.lua --blob=x:@1 --new --filter-tcp=443 --lua-desync=t9",
        );
        let base2 = strategy(
            "d",
            "--lua-init=@@lua/l.lua --blob=x:@2 --new --filter-tcp=443 --lua-desync=t1",
        );
        let refs: Vec<&Strategy> = others.iter().collect();
        let text = rotate(&base, &refs, INIT, Platform::Linux)
            .unwrap()
            .arguments
            .join(" ");
        assert!(
            text.contains("t4:strategy=4") && !text.contains("t5"),
            "{text}"
        );
        assert!(rotate(&base2, &[&clash], INIT, Platform::Linux).is_none());
    }

    #[test]
    fn on_windows_only_tcp_rotates_and_takes_the_replies() {
        let make = |id: &str, desync: &str| {
            strategy(
                id,
                &format!(
                    "--wf-tcp-out=80,443 --wf-udp-out=443 --lua-init=@@lua/l.lua \
                     --new --name=TLS --filter-tcp=443 --lua-desync={desync} \
                     --new --name=Quic --filter-udp=443 --lua-desync=q{desync}"
                ),
            )
        };
        let base = make("a", "t1");
        let other = make("b", "t2");
        let windows = rotate(&base, &[&other], INIT, Platform::Windows)
            .unwrap()
            .arguments
            .join(" ");
        assert!(windows.contains("t2:strategy=2"), "{windows}");
        assert!(!windows.contains("qt2"), "{windows}");
        assert!(
            windows.contains("--lua-init=@@lua/zapret-auto.lua --wf-tcp-in=80,443 --new"),
            "{windows}"
        );
        let linux = rotate(&base, &[&other], INIT, Platform::Linux)
            .unwrap()
            .arguments
            .join(" ");
        assert!(linux.contains("qt2:strategy=2") && !linux.contains("--wf-tcp-in"));
        // UDP alone: nothing rotates on Windows.
        let udp = |id: &str, d: &str| {
            strategy(
                id,
                &format!("--wf-udp-out=443 --new --filter-udp=443 --lua-desync={d}"),
            )
        };
        assert!(rotate(&udp("a", "x"), &[&udp("b", "y")], INIT, Platform::Windows).is_none());
    }

    #[test]
    fn skips_a_donor_that_clashes_with_an_earlier_one() {
        let make = |id: &str, blob: &str, desync: &str| {
            strategy(
                id,
                &format!(
                    "--lua-init=@@lua/l.lua{blob} --new --filter-tcp=443 --lua-desync={desync}"
                ),
            )
        };
        let base = make("a", "", "t1");
        let b = make("b", " --blob=x:@1", "t2");
        let c = make("c", " --blob=x:@2", "t3");
        let d = make("d", "", "t4");
        let text = rotate(&base, &[&b, &c, &d], INIT, Platform::Linux)
            .unwrap()
            .arguments
            .join(" ");
        assert!(
            text.contains("t2:strategy=2") && text.contains("t4:strategy=3"),
            "{text}"
        );
        assert!(!text.contains("t3") && !text.contains("x:@2"), "{text}");
    }
}
