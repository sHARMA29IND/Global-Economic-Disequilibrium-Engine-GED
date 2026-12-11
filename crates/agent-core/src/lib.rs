use std::mem::size_of;

// --- AgentId ---

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct AgentId(pub u64);

// --- AgentType ---

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum AgentType {
    MicroAgent = 0,
    StandardAgent = 1,
    AdvancedAgent = 2,
    DetailedAgent = 3,
}

// --- EmploymentStatus ---

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum EmploymentStatus {
    Employed = 0,
    Unemployed = 1,
    SelfEmployed = 2,
    Retired = 3,
}

// serde does not implement Default (required for `#[serde(skip)]`) for arrays
// larger than [T; 32]. Provide explicit default functions for each padding field.
fn default_reserved_176() -> [u8; 176] {
    [0u8; 176]
}
fn default_pad_4() -> [u8; 4] {
    [0u8; 4]
}
fn default_reserved_424() -> [u8; 424] {
    [0u8; 424]
}

// --- HouseholdAgent (target ≤256 bytes) ---
//
// Layout with #[repr(C)] (declared order, alignment rules):
//   id: u64                       offset 0,  size 8
//   region: u16                   offset 8,  size 2
//   agent_type: u8                offset 10, size 1
//   employment_status: u8         offset 11, size 1
//   population_weight: f32        offset 12, size 4
//   cash: i64                     offset 16, size 8  (align 8 ✓)
//   monthly_income: i32           offset 24, size 4
//   monthly_expenses: i32         offset 28, size 4
//   total_debt: i64               offset 32, size 8
//   savings: i64                  offset 40, size 8
//   risk_tolerance: f32           offset 48, size 4
//   price_sensitivity: f32        offset 52, size 4
//   brand_loyalty: f32            offset 56, size 4
//   consumption_propensity: f32   offset 60, size 4
//   economic_confidence: f32      offset 64, size 4
//   relationship_index: u32       offset 68, size 4
//   random_state: u64             offset 72, size 8  (align 8: 72%8==0 ✓)
//   _reserved: [u8; 176]          offset 80, size 176
//   Total = 256

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[repr(C)]
pub struct HouseholdAgent {
    pub id: u64,                     // 8
    pub region: u16,                 // 2
    pub agent_type: u8,              // 1 (AgentType as u8)
    pub employment_status: u8,       // 1
    pub population_weight: f32,      // 4
    pub cash: i64,                   // 8
    pub monthly_income: i32,         // 4
    pub monthly_expenses: i32,       // 4
    pub total_debt: i64,             // 8
    pub savings: i64,                // 8
    pub risk_tolerance: f32,         // 4
    pub price_sensitivity: f32,      // 4
    pub brand_loyalty: f32,          // 4
    pub consumption_propensity: f32, // 4
    pub economic_confidence: f32,    // 4
    pub relationship_index: u32,     // 4
    pub random_state: u64,           // 8
    // serde has no impl for [u8; N] where N > 32; skip with an explicit default.
    #[serde(skip, default = "default_reserved_176")]
    pub _reserved: [u8; 176], // pad to 256
}

const _: () = assert!(size_of::<HouseholdAgent>() <= 256);

impl HouseholdAgent {
    pub fn new(
        id: u64,
        region: u16,
        monthly_income: i32,
        monthly_expenses: i32,
        seed: u64,
    ) -> Self {
        Self {
            id,
            region,
            agent_type: AgentType::StandardAgent as u8,
            employment_status: EmploymentStatus::Employed as u8,
            population_weight: 1.0,
            cash: (monthly_income as i64) * 3,
            monthly_income,
            monthly_expenses,
            total_debt: 0,
            savings: 0,
            risk_tolerance: 0.5,
            price_sensitivity: 0.5,
            brand_loyalty: 0.5,
            consumption_propensity: 0.8,
            economic_confidence: 0.6,
            relationship_index: 0,
            random_state: seed,
            _reserved: [0u8; 176],
        }
    }
}

// --- CompanyAgent (target ≤512 bytes) ---
//
// Fields reordered so all u64/i64 come first (no implicit padding), then
// smaller fields, with explicit _pad to reach a multiple of 8, then _reserved.
//
// Layout:
//   id: u64                offset 0,  size 8
//   cash: i64              offset 8,  size 8
//   monthly_revenue: i64   offset 16, size 8
//   monthly_fixed_cost: i64 offset 24, size 8
//   inventory: i64         offset 32, size 8
//   credit_limit: i64      offset 40, size 8
//   credit_used: i64       offset 48, size 8
//   random_state: u64      offset 56, size 8
//   sector: u16            offset 64, size 2
//   region: u16            offset 66, size 2
//   employees: u32         offset 68, size 4
//   relationship_index: u32 offset 72, size 4
//   variable_cost_ratio: f32 offset 76, size 4
//   risk_profile: f32      offset 80, size 4
//   _pad: [u8; 4]          offset 84, size 4  → reaches 88 (multiple of 8)
//   _reserved: [u8; 424]   offset 88, size 424
//   Total = 512

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[repr(C)]
pub struct CompanyAgent {
    pub id: u64,                  // 0..8
    pub cash: i64,                // 8..16
    pub monthly_revenue: i64,     // 16..24
    pub monthly_fixed_cost: i64,  // 24..32
    pub inventory: i64,           // 32..40
    pub credit_limit: i64,        // 40..48
    pub credit_used: i64,         // 48..56
    pub random_state: u64,        // 56..64
    pub sector: u16,              // 64..66
    pub region: u16,              // 66..68
    pub employees: u32,           // 68..72
    pub relationship_index: u32,  // 72..76
    pub variable_cost_ratio: f32, // 76..80
    pub risk_profile: f32,        // 80..84
    // serde has no impl for [u8; N] where N > 32; skip with an explicit default.
    #[serde(skip, default = "default_pad_4")]
    pub _pad: [u8; 4], // 84..88
    #[serde(skip, default = "default_reserved_424")]
    pub _reserved: [u8; 424], // 88..512
}

const _: () = assert!(size_of::<CompanyAgent>() <= 512);

impl CompanyAgent {
    pub fn new(
        id: u64,
        sector: u16,
        region: u16,
        monthly_revenue: i64,
        monthly_fixed_cost: i64,
    ) -> Self {
        Self {
            id,
            sector,
            region,
            cash: monthly_revenue * 3,
            monthly_revenue,
            monthly_fixed_cost,
            variable_cost_ratio: 0.4,
            inventory: 1000,
            employees: 10,
            credit_limit: monthly_revenue * 6,
            credit_used: 0,
            risk_profile: 0.5,
            relationship_index: 0,
            random_state: id.wrapping_mul(0x9e3779b9),
            _pad: [0u8; 4],
            _reserved: [0u8; 424],
        }
    }
}

// --- AgentPool ---

pub struct AgentPool<T> {
    agents: Vec<T>,
}

impl<T> AgentPool<T> {
    pub fn new() -> Self {
        Self { agents: Vec::new() }
    }
    pub fn spawn(&mut self, agent: T) {
        self.agents.push(agent);
    }
    pub fn get(&self, idx: usize) -> Option<&T> {
        self.agents.get(idx)
    }
    pub fn get_mut(&mut self, idx: usize) -> Option<&mut T> {
        self.agents.get_mut(idx)
    }
    pub fn count(&self) -> usize {
        self.agents.len()
    }
}

impl<T> Default for AgentPool<T> {
    fn default() -> Self {
        Self::new()
    }
}
