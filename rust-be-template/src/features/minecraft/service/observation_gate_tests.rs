//! Transitions run on the real clock with short phases: the backend's Tokio build has
//! no pausable test clock, so every timing assertion here is a bound, never an equality.

use super::*;

const DEADLINE: Duration = Duration::from_secs(20);
const SHORT: Duration = Duration::from_millis(60);

#[tokio::test]
async fn beginning_reserves_the_deadline_and_excludes_other_callers() -> anyhow::Result<()> {
    let gate = ObservationGate::new();
    assert_eq!(gate.phase(), Some(Phase::Idle));
    let before = Instant::now();
    let reservation = gate.try_begin(DEADLINE)?;
    let after = Instant::now();
    // A held gate reports no phase and admits nobody.
    assert_eq!(gate.phase(), None);
    assert_eq!(gate.try_begin(DEADLINE).err(), Some(Busy));
    // Dropping without a report keeps the slot until the deadline and its margin pass.
    drop(reservation);
    let Some(Phase::Reserved { until }) = gate.phase() else {
        anyhow::bail!("an unreported reservation must stay reserved");
    };
    assert!(until >= before + DEADLINE + RELEASE_MARGIN);
    assert!(until <= after + DEADLINE + RELEASE_MARGIN);
    assert_eq!(gate.try_begin(DEADLINE).err(), Some(Busy));
    Ok(())
}

#[tokio::test]
async fn finishing_starts_a_cooldown_that_expires_into_availability() -> anyhow::Result<()> {
    let gate = ObservationGate::new();
    let reservation = gate.try_begin(DEADLINE)?;
    let before = Instant::now();
    reservation.finish(COOLDOWN);
    let after = Instant::now();
    let Some(Phase::CoolingDown { until }) = gate.phase() else {
        anyhow::bail!("a reported end must start the cooldown");
    };
    assert!(until >= before + COOLDOWN && until <= after + COOLDOWN);
    assert_eq!(gate.try_begin(DEADLINE).err(), Some(Busy));

    gate.set_phase(Phase::Idle).await;
    gate.try_begin(DEADLINE)?.finish(SHORT);
    tokio::time::sleep(SHORT).await;
    assert!(gate.try_begin(DEADLINE).is_ok());
    Ok(())
}

#[tokio::test]
async fn expired_reservations_admit_the_next_caller() -> anyhow::Result<()> {
    let gate = ObservationGate::new();
    gate.set_phase(Phase::Reserved {
        until: Instant::now() + SHORT,
    })
    .await;
    assert_eq!(gate.try_begin(DEADLINE).err(), Some(Busy));
    tokio::time::sleep(SHORT).await;
    assert!(gate.try_begin(DEADLINE).is_ok());
    Ok(())
}

#[tokio::test]
async fn bounded_wait_outlasts_a_running_operation_and_its_cooldown() -> anyhow::Result<()> {
    let gate = Arc::new(ObservationGate::new());
    let running = gate.try_begin(DEADLINE)?;
    let waiter = {
        let gate = Arc::clone(&gate);
        tokio::spawn(async move {
            gate.begin_within(Duration::from_secs(5), DEADLINE)
                .await
                .map(|_reservation| Instant::now())
        })
    };
    tokio::time::sleep(SHORT).await;
    let finished = Instant::now();
    running.finish(SHORT);
    // The waiter queued first, so a public caller arriving now cannot take its turn.
    assert_eq!(gate.try_begin(DEADLINE).err(), Some(Busy));
    let reserved_at = waiter.await??;
    assert!(reserved_at >= finished + SHORT);
    assert!(reserved_at < finished + Duration::from_secs(4));
    Ok(())
}

#[tokio::test]
async fn bounded_wait_refuses_long_and_unreported_reservations() -> anyhow::Result<()> {
    let gate = ObservationGate::new();
    let running = gate.try_begin(DEADLINE)?;
    let started = Instant::now();
    assert_eq!(gate.begin_within(SHORT, DEADLINE).await.err(), Some(Busy));
    assert!(started.elapsed() >= SHORT);
    // The dropped reservation has about twenty seconds left: far beyond the wait, so the
    // caller is refused at once instead of sleeping to the end of its bound.
    drop(running);
    let wait = Duration::from_secs(2);
    let refused = Instant::now();
    assert_eq!(gate.begin_within(wait, DEADLINE).await.err(), Some(Busy));
    assert!(refused.elapsed() < wait);
    // A phase that ends inside the bound is waited out.
    gate.set_phase(Phase::Reserved {
        until: Instant::now() + SHORT,
    })
    .await;
    let resumed = Instant::now();
    assert!(gate.begin_within(wait, DEADLINE).await.is_ok());
    assert!(resumed.elapsed() >= SHORT - Duration::from_millis(5));
    Ok(())
}
