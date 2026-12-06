//! Transition tests for the slot: which loads may start, and how each ends.

use std::sync::Arc;

use kcna_archive_core::service::archive::Archive;

use super::{
    state::{LoadOutcome, Reload, ServiceState, Settled, Slot},
    test_snapshot::write_snapshot,
};

fn archive() -> anyhow::Result<Arc<Archive>> {
    let directory = tempfile::tempdir()?;
    write_snapshot(directory.path())?;
    Ok(Arc::new(Archive::load_into_memory(directory.path())?))
}

fn serving(archive: &Arc<Archive>, reload: Reload) -> Slot {
    Slot::Ready {
        archive: Arc::clone(archive),
        reload,
    }
}

/// The reload phase and whether the slot serves `expected`.
fn reload_of(slot: &Slot, expected: &Arc<Archive>) -> Option<(Reload, bool)> {
    match slot {
        Slot::Ready { archive, reload } => Some((*reload, Arc::ptr_eq(archive, expected))),
        Slot::NotInstalled | Slot::Loading | Slot::Failed => None,
    }
}

#[test]
fn a_load_starts_only_when_none_is_running() -> anyhow::Result<()> {
    let archive = archive()?;
    for mut idle in [Slot::NotInstalled, Slot::Failed] {
        assert!(idle.begin_load());
        assert_eq!(idle.state(), ServiceState::Loading);
        // The load that just started refuses a second one.
        assert!(!idle.begin_load());
        assert_eq!(idle.state(), ServiceState::Loading);
    }
    for before in [Reload::Idle, Reload::Failed] {
        let mut slot = serving(&archive, before);
        assert!(slot.begin_load());
        // An earlier failure is not reported while the next reload runs.
        assert_eq!(reload_of(&slot, &archive), Some((Reload::Running, true)));
        assert!(!slot.begin_load());
        assert_eq!(reload_of(&slot, &archive), Some((Reload::Running, true)));
    }
    Ok(())
}

#[test]
fn a_load_with_nothing_serving_ends_in_what_it_found() -> anyhow::Result<()> {
    let archive = archive()?;
    let mut slot = Slot::Loading;
    assert_eq!(
        slot.finish_load(LoadOutcome::NotInstalled),
        Settled::NotInstalled
    );
    assert_eq!(slot.state(), ServiceState::NotInstalled);

    let mut slot = Slot::Loading;
    assert_eq!(slot.finish_load(LoadOutcome::Failed), Settled::Failed);
    assert_eq!(slot.state(), ServiceState::Failed);

    let mut slot = Slot::Loading;
    assert_eq!(
        slot.finish_load(LoadOutcome::Loaded(Arc::clone(&archive))),
        Settled::Installed
    );
    assert_eq!(reload_of(&slot, &archive), Some((Reload::Idle, true)));
    Ok(())
}

#[test]
fn a_reload_swaps_the_snapshot_or_keeps_it_and_remembers_the_failure() -> anyhow::Result<()> {
    let old = archive()?;
    let new = archive()?;
    for (outcome, missing) in [
        (LoadOutcome::Failed, false),
        (LoadOutcome::NotInstalled, true),
    ] {
        let mut slot = serving(&old, Reload::Running);
        assert_eq!(slot.finish_load(outcome), Settled::KeptPrevious { missing });
        assert_eq!(reload_of(&slot, &old), Some((Reload::Failed, true)));
    }
    let mut slot = serving(&old, Reload::Running);
    assert_eq!(
        slot.finish_load(LoadOutcome::Loaded(Arc::clone(&new))),
        Settled::Installed
    );
    assert_eq!(reload_of(&slot, &new), Some((Reload::Idle, true)));
    assert_eq!(reload_of(&slot, &old), Some((Reload::Idle, false)));
    Ok(())
}

#[test]
fn an_abandoned_load_ends_as_a_failed_one() -> anyhow::Result<()> {
    let archive = archive()?;
    let mut slot = Slot::Loading;
    slot.abandon_load();
    assert_eq!(slot.state(), ServiceState::Failed);
    // Failed is a state a reload can start from, so the service is not stuck.
    assert!(slot.begin_load());

    let mut slot = serving(&archive, Reload::Running);
    slot.abandon_load();
    assert_eq!(reload_of(&slot, &archive), Some((Reload::Failed, true)));
    assert!(slot.begin_load());

    // Nothing is running in these, so there is nothing to end.
    let mut slot = serving(&archive, Reload::Idle);
    slot.abandon_load();
    assert_eq!(reload_of(&slot, &archive), Some((Reload::Idle, true)));
    let mut slot = Slot::NotInstalled;
    slot.abandon_load();
    assert_eq!(slot.state(), ServiceState::NotInstalled);
    Ok(())
}
