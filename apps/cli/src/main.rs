use clap::{Parser, Subcommand};
use agent_core::{HouseholdAgent, AgentPool};
use households::HouseholdState;
use kernel::{SimRng, TimeResolution, SimClock};
use std::time::Instant;

#[derive(Parser)]
#[command(name = "ers", about = "Economic Reality Simulator CLI")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Create a world with N agents
    World {
        #[command(subcommand)]
        sub: WorldCommands,
    },
    /// Run a simulation
    Simulate {
        #[arg(long, default_value_t = 12)]
        months: u32,
        #[arg(long, default_value_t = 42)]
        seed: u64,
        #[arg(long, default_value_t = 1000)]
        agents: u64,
    },
    /// Benchmark agent throughput
    Benchmark {
        #[arg(long, default_value_t = 100_000)]
        agents: u64,
    },
}

#[derive(Subcommand)]
enum WorldCommands {
    Create {
        #[arg(long, default_value_t = 1000)]
        agents: u64,
        #[arg(long, default_value_t = 42)]
        seed: u64,
    },
}

fn main() {
    let cli = Cli::parse();
    match cli.command {
        Commands::World { sub } => match sub {
            WorldCommands::Create { agents, seed } => cmd_world_create(agents, seed),
        },
        Commands::Simulate { months, seed, agents } => cmd_simulate(months, seed, agents),
        Commands::Benchmark { agents } => cmd_benchmark(agents),
    }
}

fn cmd_world_create(n: u64, seed: u64) {
    let mut rng = SimRng::new(seed);
    let mut pool: AgentPool<HouseholdAgent> = AgentPool::new();
    for i in 0..n {
        let income = 3000 + (rng.next_u64() % 7000) as i32;
        let expenses = 2000 + (rng.next_u64() % 3000) as i32;
        pool.spawn(HouseholdAgent::new(i, (i % 10) as u16, income, expenses, rng.next_u64()));
    }
    println!("World created: {} agents, seed={}", pool.count(), seed);
    if let Some(a) = pool.get(0) {
        println!("  Agent 0: id={}, cash={}, income={}/mo", a.id, a.cash, a.monthly_income);
    }
}

fn cmd_simulate(months: u32, seed: u64, n: u64) {
    let mut rng = SimRng::new(seed);
    let mut _clock = SimClock::new(TimeResolution::Monthly);

    let mut states: Vec<HouseholdState> = (0..n).map(|i| {
        let income = 3000 + (rng.next_u64() % 7000) as i32;
        let expenses = 2000 + (rng.next_u64() % 3000) as i32;
        HouseholdState::new(HouseholdAgent::new(
            i,
            (i % 10) as u16,
            income,
            expenses,
            rng.next_u64(),
        ))
    }).collect();

    for _ in 0..months {
        for state in states.iter_mut() {
            state.step_month(1.05, 0.0, &mut rng);
        }
    }

    let mut final_cash: Vec<i64> = states.iter().map(|s| s.agent.cash).collect();
    final_cash.sort_unstable();
    let len = final_cash.len();
    let min = final_cash[0];
    let p25 = final_cash[len / 4];
    let median = final_cash[len / 2];
    let p75 = final_cash[3 * len / 4];
    let max = final_cash[len - 1];

    println!("Simulation complete: {} agents, {} months, seed={}", n, months, seed);
    println!("Final cash distribution:");
    println!("  min={} p25={} median={} p75={} max={}", min, p25, median, p75, max);
}

fn cmd_benchmark(n: u64) {
    let mut rng = SimRng::new(99);
    let mut states: Vec<HouseholdState> = (0..n).map(|i| {
        let income = 4000 + (rng.next_u64() % 5000) as i32;
        let expenses = 2500 + (rng.next_u64() % 2500) as i32;
        HouseholdState::new(HouseholdAgent::new(
            i,
            (i % 8) as u16,
            income,
            expenses,
            rng.next_u64(),
        ))
    }).collect();

    let start = Instant::now();
    for _ in 0..12 {
        for state in states.iter_mut() {
            state.step_month(1.0, 0.0, &mut rng);
        }
    }
    let elapsed = start.elapsed();
    let total_steps = n * 12;
    let per_sec = total_steps as f64 / elapsed.as_secs_f64();
    println!(
        "Benchmark: {} agents × 12 months = {} steps in {:.3}s",
        n,
        total_steps,
        elapsed.as_secs_f64()
    );
    println!("Throughput: {:.0} agent-steps/sec", per_sec);
}
