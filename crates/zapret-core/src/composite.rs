//! Composite strategy: when no single strategy passes every check, each
//! service gets the profile of the strategy that worked for it.
//!
//! A Flowseal strategy is a list of winws profiles separated by `--new`;
//! winws uses the first profile whose filters match a packet. All strategies
//! share the same filters (ports, hostlists, ipsets) and differ in the
//! `--dpi-desync*` options, so each profile is identified by its filters as a
//! slot. The composite takes the strategy that passed the most checks and
//! swaps the profiles in each service's slots for the ones of that service's
//! strategy. The `--wf-*` options (which packets reach winws at all) stay
//! from the base and are the same in every Flowseal strategy.
//!
//! A strategy with one profile for all TCP ("general (ALT5)") has no slots of
//! its own. It can still be the base: the services' profiles then go in front
//! of its catch-all profile, which winws would otherwise match first.
//!
//! Flowseal 2.0 (zapret2, `winws2`) adds two things. Options outside profiles
//! (`--lua-init`, `--blob`, `--ipcache-*`, `--wf-*`) are global and may stand
//! in any profile; the composite keeps the base's and adds the donors' that
//! are missing, and a donor that defines a blob differently cannot lend.
//! Profiles may `--import` a template (`--template=<name>`); a profile's
//! filters include its templates', and a donor lends only when the
//! templates its profile imports are the same in the base.
use crate::{
    Strategy,
    strategy::{WindowsEngine, windows_engine},
    targets::TargetList,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const ID: &str = "composite";
pub const NAME: &str = "Подобрано по сервисам";

/// Profiles a check depends on; `targets.json` names them per service.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Slot {
    /// TCP 443 to `list-google.txt`: YouTube.
    Google,
    /// TCP 80/443 to `list-general.txt`: Discord, other blocked sites.
    GeneralTcp,
    /// Discord media ports to `discord.media`.
    DiscordMedia,
    /// UDP voice ports with the Discord/STUN payload filter.
    DiscordVoice,
    /// TCP to addresses in `ipset-all.txt`: Cloudflare and others by IP.
    IpsetTcp,
}

fn has(profile: &[String], prefix: &str, needle: &str) -> bool {
    profile
        .iter()
        .any(|a| a.strip_prefix(prefix).is_some_and(|v| v.contains(needle)))
}

/// Options of zapret2 profiles and templates (its manual, "MULTI-STRATEGY",
/// "LUA PACKET PASS MODE", "LUA DESYNC ACTION"). Everything else is global.
const PROFILE_OPTIONS: [&str; 13] = [
    "--filter-",
    "--ipset",
    "--hostlist",
    "--new",
    "--skip",
    "--name=",
    "--template",
    "--cookie",
    "--import=",
    "--payload=",
    "--out-range=",
    "--in-range=",
    "--lua-desync=",
];

/// Whether `arg` belongs to the whole engine rather than to one profile.
fn global(arg: &str, engine: WindowsEngine) -> bool {
    match engine {
        WindowsEngine::Winws => arg.starts_with("--wf-"),
        WindowsEngine::Winws2 => !PROFILE_OPTIONS.iter().any(|p| arg.starts_with(p)),
    }
}

pub(crate) fn template_name(profile: &[String]) -> Option<&str> {
    profile.iter().find_map(|a| {
        (a == "--template")
            .then_some("")
            .or_else(|| a.strip_prefix("--template="))
    })
}

/// Templates of a strategy by name.
fn templates(profiles: &[Vec<String>]) -> BTreeMap<&str, &Vec<String>> {
    profiles
        .iter()
        .filter_map(|p| Some((template_name(p)?, p)))
        .collect()
}

/// A profile's filters with those of the templates it imports.
fn effective(profile: &[String], templates: &BTreeMap<&str, &Vec<String>>) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = Vec::new();
    let mut stack = vec![profile];
    while let Some(p) = stack.pop() {
        for arg in p {
            match arg.strip_prefix("--import=") {
                Some(name) if !seen.contains(&name) => {
                    seen.push(name);
                    stack.extend(templates.get(name).map(|t| t.as_slice()));
                }
                Some(_) => {}
                None => out.push(arg.clone()),
            }
        }
    }
    out
}

/// Which slot a profile fills, from its filters (with imported ones).
/// A profile for two lists at once (Flowseal 2.0 "general (ALT5)") fills
/// none: swapping it would change both services.
fn slot_of(profile: &[String], templates: &BTreeMap<&str, &Vec<String>>) -> Option<Slot> {
    if template_name(profile).is_some() {
        return None;
    }
    let profile = effective(profile, templates);
    let lists = ["list-google.txt", "list-general.txt"]
        .iter()
        .filter(|list| has(&profile, "--hostlist=", list))
        .count();
    if lists > 1 {
        return None;
    }
    slot(&profile)
}

/// Which slot a profile fills, from its filters.
pub fn slot(profile: &[String]) -> Option<Slot> {
    let tcp = profile.iter().any(|a| a.starts_with("--filter-tcp="));
    if has(profile, "--filter-l7=", "discord") {
        Some(Slot::DiscordVoice)
    } else if has(profile, "--hostlist-domains=", "discord.media") {
        Some(Slot::DiscordMedia)
    } else if tcp && has(profile, "--hostlist=", "list-google.txt") {
        Some(Slot::Google)
    } else if tcp && has(profile, "--hostlist=", "list-general.txt") {
        Some(Slot::GeneralTcp)
    } else if tcp && has(profile, "--ipset=", "ipset-all.txt") {
        Some(Slot::IpsetTcp)
    } else {
        None
    }
}

/// Profiles of a strategy, without `--new` and without the global options,
/// which come first in their order.
pub(crate) fn profiles(strategy: &Strategy) -> (Vec<String>, Vec<Vec<String>>) {
    let engine = windows_engine(strategy);
    let mut header = Vec::new();
    let mut profiles = vec![Vec::new()];
    for arg in &strategy.arguments {
        if arg == "--new" {
            profiles.push(Vec::new());
        } else if global(arg, engine) {
            header.push(arg.clone());
        } else {
            profiles.last_mut().expect("one profile").push(arg.clone());
        }
    }
    (header, profiles)
}

/// The base's global options plus the donor's missing ones; `None` when they
/// define the same blob differently (winws2 refuses duplicate blob names).
pub(crate) fn merge_globals(base: &[String], donor: &[String]) -> Option<Vec<String>> {
    let blob = |a: &String| {
        a.strip_prefix("--blob=")?
            .split(':')
            .next()
            .map(str::to_owned)
    };
    let mut merged = base.to_vec();
    for arg in donor {
        if merged.contains(arg) {
            continue;
        }
        if let Some(name) = blob(arg)
            && merged.iter().any(|m| blob(m).as_ref() == Some(&name))
        {
            return None;
        }
        merged.push(arg.clone());
    }
    Some(merged)
}

/// Whether `donor`'s `profile` works on `base`: the templates it imports are
/// the same there and their global options merge.
fn compatible(base: &Strategy, donor: &Strategy, profile: &[String]) -> bool {
    let (base_header, base_profiles) = profiles(base);
    let (donor_header, donor_profiles) = profiles(donor);
    if windows_engine(base) != windows_engine(donor)
        || merge_globals(&base_header, &donor_header).is_none()
    {
        return false;
    }
    let (base_templates, donor_templates) = (templates(&base_profiles), templates(&donor_profiles));
    let mut names: Vec<&str> = profile
        .iter()
        .filter_map(|a| a.strip_prefix("--import="))
        .collect();
    while let Some(name) = names.pop() {
        let (Some(ours), Some(theirs)) = (base_templates.get(name), donor_templates.get(name))
        else {
            return false;
        };
        if ours != theirs {
            return false;
        }
        names.extend(theirs.iter().filter_map(|a| a.strip_prefix("--import=")));
    }
    true
}

/// A TCP profile with no host, address or payload filter: it takes every TCP
/// connection on its ports, as in Flowseal's "general (ALT5)". Such a strategy
/// has no per-service slots.
fn catch_all(profile: &[String]) -> bool {
    template_name(profile).is_none()
        && profile.iter().any(|a| a.starts_with("--filter-tcp="))
        && !profile.iter().any(|a| {
            a.starts_with("--hostlist=")
                || a.starts_with("--hostlist-domains=")
                || a.starts_with("--ipset=")
                || a.starts_with("--filter-l7=")
        })
}

/// The profile `strategy` uses for `slot`, if it has one of its own.
fn own_profile(strategy: &Strategy, slot: Slot) -> Option<Vec<String>> {
    let (_, profiles) = profiles(strategy);
    let templates = templates(&profiles);
    profiles
        .iter()
        .find(|p| slot_of(p, &templates) == Some(slot))
        .cloned()
}

/// Slots of a strategy's profiles, in order.
fn slots(profiles: &[Vec<String>]) -> Vec<Option<Slot>> {
    let templates = templates(profiles);
    profiles.iter().map(|p| slot_of(p, &templates)).collect()
}

/// The slots each donor gives `base`. A donor gives a slot only from a
/// profile of its own for it. `base` takes it in place of its profile for
/// that slot or, when it has none, ahead of its catch-all profile.
fn plan<'a>(
    base: &Strategy,
    winners: &BTreeMap<String, &'a Strategy>,
    targets: &TargetList,
) -> BTreeMap<Slot, (&'a Strategy, Vec<String>)> {
    let base_profiles = profiles(base).1;
    let base_slots = slots(&base_profiles);
    let base_templates = templates(&base_profiles);
    let has_catch_all = base_profiles
        .iter()
        .any(|p| catch_all(&effective(p, &base_templates)));
    let mut chosen = BTreeMap::new();
    for (check, strategy) in winners {
        if strategy.id == base.id {
            continue;
        }
        for &slot in targets.slots(check) {
            if chosen.contains_key(&slot) {
                continue;
            }
            let in_base = base_slots.contains(&Some(slot));
            if !in_base && !has_catch_all {
                continue;
            }
            if let Some(profile) = own_profile(strategy, slot)
                && compatible(base, strategy, &profile)
            {
                chosen.insert(slot, (*strategy, profile));
            }
        }
    }
    chosen
}

/// Checks whose winner can give `base` none of their profiles, so the
/// composite on this base would still fail them.
pub fn unfilled(
    base: &Strategy,
    winners: &BTreeMap<String, &Strategy>,
    targets: &TargetList,
) -> Vec<String> {
    let chosen = plan(base, winners, targets);
    winners
        .iter()
        .filter(|(check, strategy)| {
            strategy.id != base.id
                && targets.slots(check).iter().all(|slot| {
                    chosen
                        .get(slot)
                        .is_none_or(|(donor, _)| donor.id != strategy.id)
                })
        })
        .map(|(check, _)| check.clone())
        .collect()
}

/// The composite of `base` with each check's slots taken from its winner
/// (`check id → strategy`). `None` when nothing differs from `base`.
pub fn compose(
    base: &Strategy,
    winners: &BTreeMap<String, &Strategy>,
    targets: &TargetList,
) -> Option<Strategy> {
    let chosen = plan(base, winners, targets);
    if chosen.is_empty() {
        return None;
    }
    let (mut header, base_profiles) = profiles(base);
    for (donor, _) in chosen.values() {
        header = merge_globals(&header, &profiles(donor).0).expect("checked in plan");
    }
    let base_slots = slots(&base_profiles);
    let present: Vec<Slot> = base_slots.iter().flatten().copied().collect();
    let base_templates = templates(&base_profiles);
    let first_catch_all = base_profiles
        .iter()
        .position(|p| catch_all(&effective(p, &base_templates)));
    let mut used: BTreeMap<Slot, &str> = BTreeMap::new();
    let mut result: Vec<Vec<String>> = Vec::new();
    for (i, profile) in base_profiles.into_iter().enumerate() {
        if Some(i) == first_catch_all {
            // winws takes the first matching profile, so a service's own
            // profile has to come before the one that takes all TCP.
            for (slot, (donor, own)) in &chosen {
                if !present.contains(slot) {
                    result.push(own.clone());
                    used.insert(*slot, &donor.id);
                }
            }
        }
        let replacement = base_slots[i].and_then(|s| {
            let (donor, own) = chosen.get(&s)?;
            used.insert(s, &donor.id);
            Some(own.clone())
        });
        result.push(replacement.unwrap_or(profile));
    }
    let mut arguments = header;
    for (i, profile) in result.into_iter().enumerate() {
        if i > 0 {
            arguments.push("--new".into());
        }
        arguments.extend(profile);
    }
    let mut parts = vec![format!("основа {}", base.name)];
    for (check, strategy) in winners {
        if strategy.id != base.id && targets.slots(check).iter().any(|s| used.contains_key(s)) {
            let name = targets
                .get(check)
                .map_or(check.as_str(), |t| t.name.as_str());
            parts.push(format!("{name}: {}", strategy.name));
        }
    }
    Some(Strategy {
        id: ID.into(),
        name: NAME.into(),
        description: parts.join("; "),
        supported: true,
        arguments,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strategy(id: &str, google: &str, general: &str) -> Strategy {
        let args = format!(
            "--wf-tcp=80,443 --wf-udp=443 --filter-udp=443 --hostlist=@lists/list-general.txt \
             --dpi-desync=fake --new --filter-udp=19294-19344 --filter-l7=discord,stun \
             --dpi-desync=fake --new --filter-tcp=443 --hostlist=@lists/list-google.txt \
             --dpi-desync={google} --new --filter-tcp=80,443 \
             --hostlist=@lists/list-general.txt --dpi-desync={general}"
        );
        Strategy {
            id: id.into(),
            name: id.into(),
            description: String::new(),
            supported: true,
            arguments: args.split(' ').map(String::from).collect(),
        }
    }

    #[test]
    fn each_service_gets_its_winners_profile() {
        let a = strategy("a", "multisplit", "fakedsplit");
        let b = strategy("b", "fake", "split2");
        let winners = BTreeMap::from([("youtube".to_string(), &b), ("discord".to_string(), &a)]);
        let composite = compose(&a, &winners, &TargetList::built_in()).unwrap();
        assert_eq!(composite.id, ID);
        let text = composite.arguments.join(" ");
        assert!(text.starts_with("--wf-tcp=80,443 --wf-udp=443 --filter-udp=443"));
        assert!(text.contains("--hostlist=@lists/list-google.txt --dpi-desync=fake --new"));
        assert!(text.ends_with("--hostlist=@lists/list-general.txt --dpi-desync=fakedsplit"));
        assert_eq!(
            composite.arguments.iter().filter(|a| *a == "--new").count(),
            3
        );
        assert_eq!(composite.description, "основа a; YouTube: b");
    }

    #[test]
    fn nothing_to_swap_gives_no_composite() {
        let a = strategy("a", "multisplit", "fakedsplit");
        let winners = BTreeMap::from([("youtube".to_string(), &a), ("internet".to_string(), &a)]);
        assert!(compose(&a, &winners, &TargetList::built_in()).is_none());
    }

    #[test]
    fn flowseal_profiles_have_the_expected_slots() {
        let catalog: Vec<Strategy> = serde_json::from_str(include_str!(
            "../../../contracts/golden/flowseal-1.10.4/strategies.json"
        ))
        .unwrap();
        for strategy in &catalog {
            let (header, profiles) = profiles(strategy);
            assert_eq!(header.len(), 2, "{}", strategy.id);
            let found: Vec<_> = profiles.iter().filter_map(|p| slot(p)).collect();
            // Every slot a check needs exists once in nearly every strategy.
            for wanted in [Slot::Google, Slot::GeneralTcp, Slot::DiscordVoice] {
                assert!(
                    found.iter().filter(|s| **s == wanted).count() <= 1,
                    "{} {wanted:?}",
                    strategy.id
                );
            }
        }
        let general = catalog.iter().find(|s| s.id == "general").unwrap();
        let alt = catalog.iter().find(|s| s.id == "general-alt").unwrap();
        let winners = BTreeMap::from([("youtube".to_string(), alt)]);
        let composite = compose(general, &winners, &TargetList::built_in()).unwrap();
        // Same number of profiles; only the Google profile changed.
        let (_, before) = profiles(general);
        let (_, after) = profiles(&composite);
        assert_eq!(before.len(), after.len());
        let changed: Vec<_> = before
            .iter()
            .zip(&after)
            .filter(|(b, a)| b != a)
            .map(|(b, _)| slot(b))
            .collect();
        assert!(
            changed.iter().all(|s| *s == Some(Slot::Google)),
            "{changed:?}"
        );
    }

    fn flowseal() -> Vec<Strategy> {
        serde_json::from_str(include_str!(
            "../../../contracts/golden/flowseal-1.10.4/strategies.json"
        ))
        .unwrap()
    }

    #[test]
    fn catch_all_base_gets_service_profiles_in_front() {
        let catalog = flowseal();
        let alt5 = catalog.iter().find(|s| s.id == "general-alt5").unwrap();
        let general = catalog.iter().find(|s| s.id == "general").unwrap();
        let (_, alt5_profiles) = profiles(alt5);
        assert!(alt5_profiles.iter().any(|p| catch_all(p)));
        assert!(alt5_profiles.iter().all(|p| slot(p) != Some(Slot::Google)));
        // ALT5 fixed Discord and Cloudflare, `general` fixed YouTube.
        let winners = BTreeMap::from([
            ("youtube".to_string(), general),
            ("discord".to_string(), alt5),
        ]);
        let targets = TargetList::built_in();
        assert!(unfilled(alt5, &winners, &targets).is_empty());
        let composite = compose(alt5, &winners, &targets).unwrap();
        let (_, after) = profiles(&composite);
        let google = after
            .iter()
            .position(|p| slot(p) == Some(Slot::Google))
            .expect("google profile added");
        let all_tcp = after.iter().position(|p| catch_all(p)).unwrap();
        assert!(google < all_tcp, "{after:?}");
        assert_eq!(after[google], own_profile(general, Slot::Google).unwrap());
        assert_eq!(after.len(), alt5_profiles.len() + 1);
        assert_eq!(
            composite.description,
            "основа general (ALT5); YouTube: general"
        );
    }

    fn flowseal_2() -> Vec<Strategy> {
        serde_json::from_str(include_str!(
            "../../../contracts/golden/flowseal-2.0.0/strategies.json"
        ))
        .unwrap()
    }

    fn find<'a>(catalog: &'a [Strategy], id: &str) -> &'a Strategy {
        catalog.iter().find(|s| s.id == id).unwrap()
    }

    #[test]
    fn flowseal_2_globals_stay_outside_profiles() {
        for strategy in &flowseal_2() {
            let (header, profiles) = profiles(strategy);
            assert!(
                header.iter().any(|a| a.starts_with("--lua-init=")),
                "{}",
                strategy.id
            );
            assert!(
                profiles
                    .iter()
                    .flatten()
                    .all(|a| !a.starts_with("--lua-init="))
            );
            // The two templates and, in every strategy, the YouTube WS profile.
            let templates = templates(&profiles);
            assert_eq!(templates.keys().copied().collect::<Vec<_>>(), ["h", "i"]);
            assert!(
                profiles
                    .iter()
                    .any(|p| p.contains(&"--name=GooglevideoWS".to_string()))
            );
        }
    }

    #[test]
    fn flowseal_2_donor_lends_its_profile_and_missing_lua() {
        let catalog = flowseal_2();
        let general = find(&catalog, "general");
        // ALT7 loads quic-upgrade.lua, which `general` does not.
        let alt7 = find(&catalog, "general-alt7");
        let winners = BTreeMap::from([("discord".to_string(), alt7)]);
        let targets = TargetList::built_in();
        let composite = compose(general, &winners, &targets).unwrap();
        let (header, after) = profiles(&composite);
        assert!(header.contains(&"--lua-init=@@lua/quic-upgrade.lua".to_string()));
        assert_eq!(header.iter().filter(|a| a.starts_with("--wf-")).count(), 3);
        let (_, before) = profiles(general);
        assert_eq!(before.len(), after.len());
        let changed: Vec<_> = slots(&before)
            .into_iter()
            .zip(before.iter().zip(&after))
            .filter(|(_, (b, a))| b != a)
            .map(|(slot, _)| slot)
            .collect();
        assert!(!changed.is_empty());
        assert!(
            changed
                .iter()
                .all(|s| matches!(s, Some(Slot::GeneralTcp | Slot::DiscordMedia))),
            "{changed:?}"
        );
        assert!(winws_arguments_balanced(&composite));
    }

    fn winws_arguments_balanced(s: &Strategy) -> bool {
        // No empty profile and the templates still come before their use.
        let (_, profiles) = profiles(s);
        profiles.iter().all(|p| !p.is_empty())
            && profiles.iter().position(|p| template_name(p) == Some("h"))
                < profiles
                    .iter()
                    .position(|p| p.contains(&"--import=h".to_string()))
    }

    #[test]
    fn flowseal_2_conflicting_blob_cannot_lend() {
        let catalog = flowseal_2();
        // zero4 is 0x00000000 in ALT4 and 0x0F in FAKE TLS AUTO ALT3.
        let alt4 = find(&catalog, "general-alt4");
        let alt3 = find(&catalog, "general-fake-tls-auto-alt3");
        let winners = BTreeMap::from([("youtube".to_string(), alt3)]);
        let targets = TargetList::built_in();
        assert!(compose(alt4, &winners, &targets).is_none());
        assert_eq!(unfilled(alt4, &winners, &targets), ["youtube"]);
        // Without the conflict the same profile is lent.
        let general = find(&catalog, "general");
        assert!(compose(general, &winners, &targets).is_some());
    }

    #[test]
    fn flowseal_2_profile_for_two_lists_has_no_slot() {
        let catalog = flowseal_2();
        let alt5 = find(&catalog, "general-alt5");
        let (_, profiles) = profiles(alt5);
        // "Domain TLS" there covers both the general and the Google list.
        assert!(!slots(&profiles).contains(&Some(Slot::Google)));
        let general = find(&catalog, "general");
        let winners = BTreeMap::from([("youtube".to_string(), alt5)]);
        assert_eq!(
            unfilled(general, &winners, &TargetList::built_in()),
            ["youtube"]
        );
    }

    #[test]
    fn engines_do_not_mix() {
        let old = flowseal();
        let new = flowseal_2();
        let winners = BTreeMap::from([("youtube".to_string(), find(&new, "general-alt"))]);
        assert!(compose(find(&old, "general"), &winners, &TargetList::built_in()).is_none());
    }

    #[test]
    fn catch_all_winner_cannot_lend_a_slot() {
        let catalog = flowseal();
        let alt5 = catalog.iter().find(|s| s.id == "general-alt5").unwrap();
        let general = catalog.iter().find(|s| s.id == "general").unwrap();
        let winners = BTreeMap::from([("youtube".to_string(), alt5)]);
        let targets = TargetList::built_in();
        // On `general` the YouTube fix is lost; on ALT5 nothing needs a swap.
        assert_eq!(unfilled(general, &winners, &targets), ["youtube"]);
        assert!(compose(general, &winners, &targets).is_none());
        assert!(unfilled(alt5, &winners, &targets).is_empty());
    }
}
