use arrow::array::{Array, StringArray, UInt8Array};
use arrow::datatypes::{DataType, Field, Schema};
use arrow::record_batch::RecordBatch;
use arrow_ipc::reader::StreamReader;
use arrow_ipc::writer::StreamWriter;
use serde::{Deserialize, Serialize};
use std::io::Cursor;
use std::sync::Arc;
use uuid::Uuid;

use crate::job::{Job, JobResult, JobStatus};

/// Type of message in the system
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MessageType {
    JobSubmit,
    JobRequest,
    JobResult,
    JobAck,
    Heartbeat,
    WorkerRegister,
    WorkerUnregister,
}

/// Arrow-based message format for zero-cost cross-language communication
#[derive(Debug, Clone)]
pub struct JobMessage {
    pub message_type: MessageType,
    pub job_id: Option<Uuid>,
    pub task_name: Option<String>,
    pub payload: Option<Vec<u8>>, // Arrow RecordBatch serialized
    pub result: Option<Vec<u8>>,  // Arrow RecordBatch serialized
    pub error: Option<String>,
    pub status: Option<JobStatus>,
}

impl JobMessage {
    /// Create a message to submit a job
    pub fn submit_job(job: &Job) -> Self {
        Self {
            message_type: MessageType::JobSubmit,
            job_id: Some(job.id),
            task_name: Some(job.task_name.clone()),
            payload: Some(job.payload.clone()),
            result: None,
            error: None,
            status: Some(job.status),
        }
    }

    /// Create a message to request a job
    pub fn request_job(task_name: Option<String>) -> Self {
        Self {
            message_type: MessageType::JobRequest,
            job_id: None,
            task_name,
            payload: None,
            result: None,
            error: None,
            status: None,
        }
    }

    /// Create a message with job result
    pub fn job_result(result: JobResult) -> Self {
        Self {
            message_type: MessageType::JobResult,
            job_id: Some(result.job_id),
            task_name: None,
            payload: None,
            result: result.result,
            error: result.error,
            status: Some(result.status),
        }
    }

    /// Serialize message to Arrow IPC format
    pub fn to_arrow_bytes(&self) -> anyhow::Result<Vec<u8>> {
        let schema = Self::message_schema();
        let mut writer = StreamWriter::try_new(Vec::new(), &schema)?;

        // Create arrays for the message - all must have length 1
        use arrow::array::BinaryArray;
        let message_type = StringArray::from(vec![format!("{:?}", self.message_type)]);
        let job_id = StringArray::from(vec![self
            .job_id
            .map(|id| id.to_string())
            .unwrap_or_default()]);
        let task_name = StringArray::from(
            vec![self.task_name.as_deref().unwrap_or_default()],
        );
        let payload = if let Some(ref p) = self.payload {
            BinaryArray::from(vec![Some(p.as_slice())])
        } else {
            BinaryArray::from(vec![Some(&[] as &[u8])])
        };
        let result = if let Some(ref r) = self.result {
            BinaryArray::from(vec![Some(r.as_slice())])
        } else {
            BinaryArray::from(vec![Some(&[] as &[u8])])
        };
        let error = StringArray::from(vec![self.error.as_deref().unwrap_or_default()]);
        let status = StringArray::from(vec![self
            .status
            .map(|s| format!("{:?}", s))
            .unwrap_or_default()]);

        use std::sync::Arc;
        let batch = RecordBatch::try_new(
            Arc::new(schema.clone()),
            vec![
                Arc::new(message_type) as Arc<dyn Array>,
                Arc::new(job_id) as Arc<dyn Array>,
                Arc::new(task_name) as Arc<dyn Array>,
                Arc::new(payload) as Arc<dyn Array>,
                Arc::new(result) as Arc<dyn Array>,
                Arc::new(error) as Arc<dyn Array>,
                Arc::new(status) as Arc<dyn Array>,
            ],
        )?;

        writer.write(&batch)?;
        writer.finish()?;
        Ok(writer.into_inner()?)
    }

    /// Deserialize message from Arrow IPC format
    pub fn from_arrow_bytes(data: &[u8]) -> anyhow::Result<Self> {
        let mut reader = StreamReader::try_new(Cursor::new(data), None)?;

        let batch = reader
            .next()
            .transpose()?
            .ok_or_else(|| anyhow::anyhow!("No batch in message"))?;

        let schema = batch.schema();
        if schema.fields().len() < 7 {
            anyhow::bail!("Invalid message schema");
        }

        // Extract fields
        let message_type_str = Self::extract_string(&batch, 0)?;
        let job_id_str = Self::extract_string(&batch, 1)?;
        let task_name = Self::extract_string(&batch, 2)?;
        let payload = Self::extract_bytes(&batch, 3)?;
        let result = Self::extract_bytes(&batch, 4)?;
        let error = Self::extract_string(&batch, 5)?;
        let status_str = Self::extract_string(&batch, 6)?;

        let message_type = match message_type_str.as_str() {
            "JobSubmit" => MessageType::JobSubmit,
            "JobRequest" => MessageType::JobRequest,
            "JobResult" => MessageType::JobResult,
            "JobAck" => MessageType::JobAck,
            "Heartbeat" => MessageType::Heartbeat,
            "WorkerRegister" => MessageType::WorkerRegister,
            "WorkerUnregister" => MessageType::WorkerUnregister,
            _ => anyhow::bail!("Unknown message type: {}", message_type_str),
        };

        let job_id = if job_id_str.is_empty() {
            None
        } else {
            Some(Uuid::parse_str(&job_id_str)?)
        };

        let status = if status_str.is_empty() {
            None
        } else {
            Some(match status_str.as_str() {
                "Pending" => JobStatus::Pending,
                "Queued" => JobStatus::Queued,
                "Running" => JobStatus::Running,
                "Completed" => JobStatus::Completed,
                "Failed" => JobStatus::Failed,
                "Retrying" => JobStatus::Retrying,
                _ => anyhow::bail!("Unknown status: {}", status_str),
            })
        };

        Ok(Self {
            message_type,
            job_id,
            task_name: if task_name.is_empty() { None } else { Some(task_name) },
            payload: if payload.is_empty() { None } else { Some(payload) },
            result: if result.is_empty() { None } else { Some(result) },
            error: if error.is_empty() { None } else { Some(error) },
            status,
        })
    }

    fn message_schema() -> Schema {
        Schema::new(vec![
            Field::new("message_type", DataType::Utf8, false),
            Field::new("job_id", DataType::Utf8, false),
            Field::new("task_name", DataType::Utf8, false),
            Field::new("payload", DataType::Binary, false),
            Field::new("result", DataType::Binary, false),
            Field::new("error", DataType::Utf8, false),
            Field::new("status", DataType::Utf8, false),
        ])
    }

    fn extract_string(batch: &RecordBatch, idx: usize) -> anyhow::Result<String> {
        let array = batch
            .column(idx)
            .as_any()
            .downcast_ref::<StringArray>()
            .ok_or_else(|| anyhow::anyhow!("Invalid string array at index {}", idx))?;
        Ok(array.value(0).to_string())
    }

    fn extract_bytes(batch: &RecordBatch, idx: usize) -> anyhow::Result<Vec<u8>> {
        use arrow::array::BinaryArray;
        let array = batch
            .column(idx)
            .as_any()
            .downcast_ref::<BinaryArray>()
            .ok_or_else(|| anyhow::anyhow!("Invalid binary array at index {}", idx))?;
        Ok(array.value(0).to_vec())
    }
}

/// Helper to serialize arbitrary data to Arrow format
pub fn serialize_to_arrow<T: Serialize>(data: &T) -> anyhow::Result<Vec<u8>> {
    let json = serde_json::to_vec(data)?;
    // For now, we'll wrap JSON in Arrow. In production, you'd want to use Arrow's native types
    use arrow::array::BinaryArray;
    let schema = Schema::new(vec![Field::new("data", DataType::Binary, false)]);
    let array = BinaryArray::from(vec![Some(json.as_slice())]);
    use std::sync::Arc;
    let schema_ref = Arc::new(schema.clone());
    let batch = RecordBatch::try_new(
        schema_ref.clone(),
        vec![Arc::new(array) as Arc<dyn Array>],
    )?;
    
    let mut writer = StreamWriter::try_new(Vec::new(), &schema_ref)?;
    writer.write(&batch)?;
    writer.finish()?;
    Ok(writer.into_inner()?)
}

/// Helper to deserialize Arrow format to arbitrary data
pub fn deserialize_from_arrow<T: for<'de> Deserialize<'de>>(data: &[u8]) -> anyhow::Result<T> {
    use arrow::array::BinaryArray;
    let mut reader = StreamReader::try_new(Cursor::new(data), None)?;
    let batch = reader
        .next()
        .transpose()?
        .ok_or_else(|| anyhow::anyhow!("No batch in data"))?;
    
    let array = batch
        .column(0)
        .as_any()
        .downcast_ref::<BinaryArray>()
        .ok_or_else(|| anyhow::anyhow!("Invalid binary array"))?;
    
    let json = array.value(0);
    Ok(serde_json::from_slice(json)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::job::Job;

    #[test]
    fn test_message_submit_job() {
        let job = Job::new("test_task".to_string(), vec![1, 2, 3], 0);
        let msg = JobMessage::submit_job(&job);
        
        assert_eq!(msg.message_type, MessageType::JobSubmit);
        assert_eq!(msg.job_id, Some(job.id));
        assert_eq!(msg.task_name, Some("test_task".to_string()));
        assert_eq!(msg.payload, Some(vec![1, 2, 3]));
    }

    #[test]
    fn test_message_request_job() {
        let msg = JobMessage::request_job(Some("test_task".to_string()));
        assert_eq!(msg.message_type, MessageType::JobRequest);
        assert_eq!(msg.task_name, Some("test_task".to_string()));
        
        let msg = JobMessage::request_job(None);
        assert_eq!(msg.message_type, MessageType::JobRequest);
        assert_eq!(msg.task_name, None);
    }

    #[test]
    fn test_message_job_result() {
        let result = JobResult {
            job_id: Uuid::new_v4(),
            status: JobStatus::Completed,
            result: Some(vec![4, 5, 6]),
            error: None,
            completed_at: chrono::Utc::now(),
        };
        
        let msg = JobMessage::job_result(result.clone());
        assert_eq!(msg.message_type, MessageType::JobResult);
        assert_eq!(msg.job_id, Some(result.job_id));
        assert_eq!(msg.status, Some(JobStatus::Completed));
        assert_eq!(msg.result, Some(vec![4, 5, 6]));
    }

    #[tokio::test]
    async fn test_message_serialization_roundtrip() {
        let job = Job::new("test_task".to_string(), vec![1, 2, 3], 0);
        let original_msg = JobMessage::submit_job(&job);
        
        // Serialize
        let bytes = original_msg.to_arrow_bytes().unwrap();
        assert!(!bytes.is_empty());
        
        // Deserialize
        let deserialized_msg = JobMessage::from_arrow_bytes(&bytes).unwrap();
        
        assert_eq!(deserialized_msg.message_type, original_msg.message_type);
        assert_eq!(deserialized_msg.job_id, original_msg.job_id);
        assert_eq!(deserialized_msg.task_name, original_msg.task_name);
        // Payload comparison - both should be Some with same content
        match (&deserialized_msg.payload, &original_msg.payload) {
            (Some(d), Some(o)) => assert_eq!(d, o),
            (None, None) => {},
            _ => panic!("Payload mismatch"),
        }
    }

    #[test]
    fn test_serialize_deserialize_arrow() {
        #[derive(Serialize, Deserialize, PartialEq, Debug)]
        struct TestData {
            value: i32,
            name: String,
        }
        
        let data = TestData {
            value: 42,
            name: "test".to_string(),
        };
        
        // Test serialization/deserialization
        let bytes = serialize_to_arrow(&data).unwrap();
        assert!(!bytes.is_empty());
        
        // Note: deserialize_from_arrow expects the same format as serialize_to_arrow
        // which wraps JSON in Arrow binary format
        let deserialized: TestData = deserialize_from_arrow(&bytes).unwrap();
        assert_eq!(data.value, deserialized.value);
        assert_eq!(data.name, deserialized.name);
    }
}

