use crate::broker::Broker;
use crate::worker::WorkerConfig;
use anyhow::Result;
use nix::sys::signal;
use nix::unistd::Pid;
use std::collections::HashMap;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use tokio::sync::RwLock;
use tokio::time::{interval, Duration};
use tracing::{error, info, warn};
use uuid::Uuid;

/// Supervises worker processes and ensures they stay alive
pub struct Supervisor {
    broker: Arc<Broker>,
    workers: Arc<RwLock<HashMap<Uuid, SupervisedWorker>>>,
    configs: Arc<RwLock<HashMap<Uuid, WorkerConfig>>>,
}

struct SupervisedWorker {
    config: WorkerConfig,
    process: Child,
    worker_id: Uuid,
    restarts: u32,
    last_restart: chrono::DateTime<chrono::Utc>,
}

impl Supervisor {
    pub fn new(broker: Arc<Broker>) -> Self {
        Self {
            broker,
            workers: Arc::new(RwLock::new(HashMap::new())),
            configs: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Start a worker process
    pub async fn start_worker(&self, config: WorkerConfig) -> Result<Uuid> {
        let worker_id = Uuid::new_v4();
        info!("Starting worker {} with command: {:?}", worker_id, config.command);
        
        let mut child = Command::new(&config.command[0])
            .args(&config.command[1..])
            .envs(&config.env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        
        let task_names = config.task_names.clone();
        let supervised = SupervisedWorker {
            config: config.clone(),
            process: child,
            worker_id,
            restarts: 0,
            last_restart: chrono::Utc::now(),
        };
        
        {
            let mut workers = self.workers.write().await;
            workers.insert(worker_id, supervised);
        }
        
        {
            let mut configs = self.configs.write().await;
            configs.insert(worker_id, config);
        }
        
        // Register with broker
        self.broker
            .register_worker(worker_id, task_names)
            .await?;
        
        info!("Worker {} started successfully", worker_id);
        Ok(worker_id)
    }

    /// Stop a worker process
    pub async fn stop_worker(&self, worker_id: Uuid) -> Result<()> {
        info!("Stopping worker {}", worker_id);
        
        let mut workers = self.workers.write().await;
        if let Some(mut worker) = workers.remove(&worker_id) {
            // Try graceful shutdown first
            if let Err(e) = signal::kill(
                Pid::from_raw(worker.process.id() as i32),
                signal::Signal::SIGTERM,
            ) {
                warn!("Failed to send SIGTERM to worker {}: {}", worker_id, e);
            }
            
            // Wait a bit for graceful shutdown
            tokio::time::sleep(Duration::from_secs(2)).await;
            
            // Force kill if still running
            if let Err(e) = worker.process.kill() {
                warn!("Failed to kill worker {}: {}", worker_id, e);
            }
            
            let _ = worker.process.wait();
        }
        
        // Unregister from broker
        self.broker.unregister_worker(worker_id).await?;
        
        {
            let mut configs = self.configs.write().await;
            configs.remove(&worker_id);
        }
        
        info!("Worker {} stopped", worker_id);
        Ok(())
    }

    /// Start supervision loop
    pub async fn supervise(&self) -> Result<()> {
        let mut interval = interval(Duration::from_secs(5));
        
        loop {
            interval.tick().await;
            
            let mut to_restart = Vec::new();
            let mut to_unregister = Vec::new();
            
            {
                let mut workers = self.workers.write().await;
                for (worker_id, worker) in workers.iter_mut() {
                    // Check if process is still alive
                    match worker.process.try_wait() {
                        Ok(Some(status)) => {
                            warn!(
                                "Worker {} exited with status: {:?}",
                                worker_id, status
                            );
                            
                            // Check if we should restart
                            if worker.restarts < worker.config.max_restarts {
                                let now = chrono::Utc::now();
                                let time_since_restart = now.signed_duration_since(worker.last_restart);
                                
                                if time_since_restart.num_seconds() >= worker.config.restart_delay_secs as i64 {
                                    to_restart.push((*worker_id, worker.config.clone()));
                                }
                            } else {
                                error!(
                                    "Worker {} exceeded max restarts ({}), not restarting",
                                    worker_id, worker.config.max_restarts
                                );
                                to_unregister.push(*worker_id);
                            }
                        }
                        Ok(None) => {
                            // Process is still running, update heartbeat
                            let _ = self.broker.update_heartbeat(*worker_id).await;
                        }
                        Err(e) => {
                            error!("Error checking worker {} status: {}", worker_id, e);
                        }
                    }
                }
            }
            
            // Unregister workers that exceeded max restarts
            for worker_id in to_unregister {
                let _ = self.broker.unregister_worker(worker_id).await;
                let mut workers = self.workers.write().await;
                workers.remove(&worker_id);
            }
            
            // Restart workers that need it
            for (worker_id, config) in to_restart {
                info!("Restarting worker {}", worker_id);
                if let Err(e) = self.restart_worker(worker_id, config).await {
                    error!("Failed to restart worker {}: {}", worker_id, e);
                }
            }
        }
    }

    async fn restart_worker(&self, worker_id: Uuid, config: WorkerConfig) -> Result<()> {
        // Remove old worker entry
        {
            let mut workers = self.workers.write().await;
            if let Some(mut worker) = workers.remove(&worker_id) {
                let _ = worker.process.kill();
                let _ = worker.process.wait();
            }
        }
        
        // Start new process
        let mut child = Command::new(&config.command[0])
            .args(&config.command[1..])
            .envs(&config.env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        
        let mut workers = self.workers.write().await;
        if let Some(worker) = workers.get_mut(&worker_id) {
            worker.process = child;
            worker.restarts += 1;
            worker.last_restart = chrono::Utc::now();
        } else {
            // Create new entry if it doesn't exist
            workers.insert(
                worker_id,
                SupervisedWorker {
                    config: config.clone(),
                    process: child,
                    worker_id,
                    restarts: 1,
                    last_restart: chrono::Utc::now(),
                },
            );
        }
        
        info!("Worker {} restarted (attempt {})", worker_id, workers[&worker_id].restarts);
        Ok(())
    }

    /// Get list of active worker IDs
    pub async fn list_workers(&self) -> Vec<Uuid> {
        let workers = self.workers.read().await;
        workers.keys().cloned().collect()
    }
}

