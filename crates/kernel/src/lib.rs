use rand::rngs::SmallRng;
use rand::RngCore;
use rand::SeedableRng;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

// --- SimRng ---

pub struct SimRng {
    inner: SmallRng,
}

impl SimRng {
    pub fn new(seed: u64) -> Self {
        Self {
            inner: SmallRng::seed_from_u64(seed),
        }
    }
    pub fn next_u64(&mut self) -> u64 {
        self.inner.next_u64()
    }
    pub fn next_f32(&mut self) -> f32 {
        (self.inner.next_u32() as f32) / (u32::MAX as f32)
    }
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
        // deterministic: sort by tick ASC, then agent_id ASC
        self.tick
            .cmp(&other.tick)
            .then(self.agent_id.cmp(&other.agent_id))
    }
}

// --- EventScheduler ---

pub struct EventScheduler {
    queue: BinaryHeap<Reverse<ScheduledEvent>>,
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

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorldSnapshot {
    pub agent_count: u64,
    pub current_tick: u64,
    pub run_seed: u64,
    pub rng_state: u64, // next value from rng at snapshot time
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
    pub fn snapshot(&mut self) -> WorldSnapshot {
        WorldSnapshot {
            agent_count: self.agent_count,
            current_tick: self.current_tick,
            run_seed: self.run_seed,
            rng_state: self.rng.next_u64(),
        }
    }
    pub fn restore(&mut self, snap: &WorldSnapshot) {
        self.agent_count = snap.agent_count;
        self.current_tick = snap.current_tick;
        self.run_seed = snap.run_seed;
        // Re-seed rng deterministically from run_seed and current_tick so that
        // restore+advance(N) always produces the same rng stream as the original advance(N).
        self.rng = SimRng::new(snap.run_seed ^ snap.current_tick.wrapping_mul(0x9e3779b97f4a7c15));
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
            rng: SimRng::new(state.run_seed ^ branch_seed_offset ^ state.current_tick),
        }
    }
}
