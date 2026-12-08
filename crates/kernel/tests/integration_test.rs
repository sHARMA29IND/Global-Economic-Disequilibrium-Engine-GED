use kernel::WorldState;

#[test]
fn snapshot_restore_determinism() {
    // Create world with seed 42, advance 100 ticks, snapshot.
    let mut world = WorldState::new(100, 42);
    world.advance(100);
    let snap = world.snapshot();
    assert_eq!(snap.current_tick, 100);

    // --- First restore: advance 50 and draw two values ---
    world.restore(&snap);
    assert_eq!(world.current_tick, 100);
    world.advance(50);
    let tick_after_150 = world.current_tick;
    let v1 = world.rng.next_u64();
    let v2 = world.rng.next_u64();

    // --- Second restore from the same snapshot ---
    world.restore(&snap);
    assert_eq!(world.current_tick, 100);
    world.advance(50);
    let tick_after_restore_plus_50 = world.current_tick;

    // Tick must match across both runs.
    assert_eq!(tick_after_150, tick_after_restore_plus_50);

    // rng stream must be identical: same snapshot → same seed → same values.
    let r1 = world.rng.next_u64();
    let r2 = world.rng.next_u64();
    assert_eq!(v1, r1, "rng stream must be identical after restore+advance");
    assert_eq!(v2, r2, "rng stream must be identical after restore+advance");
}
