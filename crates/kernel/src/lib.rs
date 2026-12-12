use std::cmp::Reverse;
use std::collections::BinaryHeap;

// --- SimRng ---

/// Small, portable SplitMix64 stream used by the simulation kernel.
///
/// Its entire state fits in one word, so a world snapshot can resume the exact
/// same random stream instead of trying to reconstruct it from elapsed ticks.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SimRng {
    state: u64,
}

impl SimRng {
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e3779b97f4a7c15);
        mix64(self.state)
    }

    pub fn next_f32(&mut self) -> f32 {
        // Use 24 random bits so the result is always in [0, 1), including on
        // platforms where f32 cannot represent u32::MAX exactly.
        ((self.next_u64() >> 40) as u32) as f32 / (1_u32 << 24) as f32
    }

    fn from_state(state: u64) -> Self {
        Self { state }
    }

    fn fork(&self, branch_seed_offset: u64) -> Self {
        if branch_seed_offset == 0 {
            return self.clone();
        }
        Self::new(mix64(self.state ^ branch_seed_offset))
    }
}

fn mix64(mut value: u64) -> u64 {
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
    value ^ (value >> 31)
}

// --- TimeResolution ---

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum TimeResolution {
    Intraday,
    Daily,
    Weekly,
    Monthly,
    Quarterly,
    Annual,
}

// --- SimClock ---

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SimClock {
    current_tick: u64,
    resolution: TimeResolution,
}

impl SimClock {
    pub fn new(resolution: TimeResolution) -> Self {
        Self {
            current_tick: 0,
            resolution,
        }
    }
    pub fn tick(&self) -> u64 {
        self.current_tick
    }
    pub fn advance(&mut self, ticks: u64) {
        self.current_tick = self.current_tick.checked_add(ticks).expect("tick overflow");
    }
    pub fn current_tick(&self) -> u64 {
        self.current_tick
    }
    pub fn to_date(&self) -> String {
        format!("tick:{}", self.current_tick)
    }
}

// --- EventType ---

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum EventType {
    AgentStep,
    MarketClear,
    PayrollRun,
    PolicyUpdate,
}

impl EventType {
    /// Same-tick economic settlement order: policy rules apply first, payroll
    /// settles before agents make their decisions, and submitted market orders
    /// clear after those decisions.
    fn settlement_priority(&self) -> u8 {
        match self {
            Self::PolicyUpdate => 0,
            Self::PayrollRun => 1,
            Self::AgentStep => 2,
            Self::MarketClear => 3,
        }
    }
}

// --- ScheduledEvent ---

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScheduledEvent {
    pub tick: u64,
    pub agent_id: u64,
    pub event_type: EventType,
}

impl PartialOrd for ScheduledEvent {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ScheduledEvent {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        // Deterministic: tick ASC, settlement phase ASC, agent ID ASC.
        self.tick
            .cmp(&other.tick)
            .then(
                self.event_type
                    .settlement_priority()
                    .cmp(&other.event_type.settlement_priority()),
            )
            .then(self.agent_id.cmp(&other.agent_id))
    }
}

// --- EventScheduler ---

pub struct EventScheduler {
    queue: BinaryHeap<Reverse<ScheduledEvent>>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EventSchedulerSnapshot {
    pub pending_events: Vec<ScheduledEvent>,
}

impl EventScheduler {
    pub fn new() -> Self {
        Self {
            queue: BinaryHeap::new(),
        }
    }
    pub fn schedule(&mut self, event: ScheduledEvent) {
        self.queue.push(Reverse(event));
    }
    pub fn pop_next(&mut self) -> Option<ScheduledEvent> {
        self.queue.pop().map(|Reverse(e)| e)
    }

    pub fn snapshot(&self) -> EventSchedulerSnapshot {
        let mut pending_events: Vec<_> = self
            .queue
            .iter()
            .map(|Reverse(event)| event.clone())
            .collect();
        pending_events.sort();
        EventSchedulerSnapshot { pending_events }
    }

    pub fn restore(snapshot: &EventSchedulerSnapshot) -> Self {
        let mut scheduler = Self::new();
        for event in &snapshot.pending_events {
            scheduler.schedule(event.clone());
        }
        scheduler
    }
    pub fn peek_tick(&self) -> Option<u64> {
        self.queue.peek().map(|Reverse(e)| e.tick)
    }
    pub fn len(&self) -> usize {
        self.queue.len()
    }
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
}

impl Default for EventScheduler {
    fn default() -> Self {
        Self::new()
    }
}

// --- WorldSnapshot ---

/// Kernel clock and RNG metadata. Entity pools and pending events are held by
/// separate systems and must be snapshotted alongside this value by a world
/// coordinator.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorldSnapshot {
    pub agent_count: u64,
    pub current_tick: u64,
    pub run_seed: u64,
    /// Exact SplitMix64 state, captured without drawing from the stream.
    pub rng_state: u64,
}

// --- WorldState ---

pub struct WorldState {
    pub agent_count: u64,
    pub current_tick: u64,
    pub run_seed: u64,
    pub rng: SimRng,
}

impl WorldState {
    pub fn new(agent_count: u64, run_seed: u64) -> Self {
        Self {
            agent_count,
            current_tick: 0,
            run_seed,
            rng: SimRng::new(run_seed),
        }
    }
    pub fn advance(&mut self, ticks: u64) {
        self.current_tick = self.current_tick.checked_add(ticks).expect("tick overflow");
    }
    pub fn snapshot(&self) -> WorldSnapshot {
        WorldSnapshot {
            agent_count: self.agent_count,
            current_tick: self.current_tick,
            run_seed: self.run_seed,
            rng_state: self.rng.state,
        }
    }
    pub fn restore(&mut self, snap: &WorldSnapshot) {
        self.agent_count = snap.agent_count;
        self.current_tick = snap.current_tick;
        self.run_seed = snap.run_seed;
        self.rng = SimRng::from_state(snap.rng_state);
    }
}

// --- BranchManager ---

pub struct BranchManager;

impl BranchManager {
    pub fn branch(state: &WorldState, branch_seed_offset: u64) -> WorldState {
        WorldState {
            agent_count: state.agent_count,
            current_tick: state.current_tick,
            run_seed: state.run_seed ^ branch_seed_offset,
            rng: state.rng.fork(branch_seed_offset),
        }
    }
}
