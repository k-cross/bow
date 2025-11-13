use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Configuration for a worker process
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerConfig {
    /// Command to execute (first element is program, rest are args)
    pub command: Vec<String>,
    /// Environment variables to set
    pub env: HashMap<String, String>,
    /// Task names this worker can handle
    pub task_names: Vec<String>,
    /// Maximum number of restarts before giving up
    pub max_restarts: u32,
    /// Delay in seconds before restarting
    pub restart_delay_secs: u32,
}

impl Default for WorkerConfig {
    fn default() -> Self {
        Self {
            command: Vec::new(),
            env: HashMap::new(),
            task_names: Vec::new(),
            max_restarts: 5,
            restart_delay_secs: 5,
        }
    }
}

impl WorkerConfig {
    pub fn new(command: Vec<String>, task_names: Vec<String>) -> Self {
        Self {
            command,
            env: HashMap::new(),
            task_names,
            max_restarts: 5,
            restart_delay_secs: 5,
        }
    }

    pub fn with_env(mut self, env: HashMap<String, String>) -> Self {
        self.env = env;
        self
    }

    pub fn with_max_restarts(mut self, max_restarts: u32) -> Self {
        self.max_restarts = max_restarts;
        self
    }

    pub fn with_restart_delay(mut self, delay_secs: u32) -> Self {
        self.restart_delay_secs = delay_secs;
        self
    }
}

