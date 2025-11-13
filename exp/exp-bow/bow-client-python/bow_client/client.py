"""Python client for Bow job system using Arrow for zero-cost data passing."""
import socket
import struct
import uuid
from typing import Optional, List, Dict, Any
import pyarrow as pa
import pyarrow.ipc as ipc
from io import BytesIO
import json


class BowClient:
    """Client for workers to request and process jobs."""
    
    def __init__(self, addr: str, task_names: List[str]):
        """
        Connect to Bow broker.
        
        Args:
            addr: Broker address (e.g., "127.0.0.1:6379")
            task_names: List of task names this worker can handle
        """
        self.addr = addr
        self.task_names = task_names
        self.worker_id = uuid.uuid4()
        self.sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        host, port = addr.split(":")
        self.sock.connect((host, int(port)))
        
        # Register with broker
        self._register()
    
    def _register(self):
        """Register this worker with the broker."""
        task_names_bytes = json.dumps(self.task_names).encode()
        
        # Create Arrow schema and array
        schema = pa.schema([pa.field("data", pa.binary())])
        array = pa.array([task_names_bytes], type=pa.binary())
        batch = pa.record_batch([array], schema=schema)
        
        # Serialize to Arrow IPC
        sink = BytesIO()
        writer = ipc.new_stream(sink, schema)
        writer.write_batch(batch)
        writer.close()
        payload = sink.getvalue()
        
        # Create register message
        message = self._create_message(
            message_type="WorkerRegister",
            payload=payload
        )
        self._send_message(message)
    
    def request_job(self, task_name: Optional[str] = None) -> Optional[Dict[str, Any]]:
        """
        Request a job from the broker.
        
        Args:
            task_name: Optional specific task name to request
            
        Returns:
            Job dict with 'id', 'task_name', and 'payload' (Arrow bytes), or None
        """
        message = self._create_message(
            message_type="JobRequest",
            task_name=task_name
        )
        self._send_message(message)
        
        response = self._receive_message()
        if response and response.get("message_type") == "JobSubmit":
            return {
                "id": response.get("job_id"),
                "task_name": response.get("task_name"),
                "payload": response.get("payload"),
            }
        return None
    
    def submit_result(self, job_id: uuid.UUID, result: Optional[bytes] = None, 
                     error: Optional[str] = None, status: str = "Completed"):
        """
        Submit job result to broker.
        
        Args:
            job_id: Job UUID
            result: Optional Arrow-serialized result data
            error: Optional error message
            status: Job status ("Completed", "Failed", etc.)
        """
        message = self._create_message(
            message_type="JobResult",
            job_id=str(job_id),
            result=result,
            error=error,
            status=status
        )
        self._send_message(message)
    
    def heartbeat(self):
        """Send heartbeat to broker."""
        message = self._create_message(message_type="Heartbeat")
        self._send_message(message)
    
    def _create_message(self, message_type: str, job_id: Optional[str] = None,
                       task_name: Optional[str] = None, payload: Optional[bytes] = None,
                       result: Optional[bytes] = None, error: Optional[str] = None,
                       status: Optional[str] = None) -> bytes:
        """Create an Arrow-serialized message."""
        schema = pa.schema([
            pa.field("message_type", pa.string()),
            pa.field("job_id", pa.string()),
            pa.field("task_name", pa.string()),
            pa.field("payload", pa.binary()),
            pa.field("result", pa.binary()),
            pa.field("error", pa.string()),
            pa.field("status", pa.string()),
        ])
        
        message_type_arr = pa.array([message_type], type=pa.string())
        job_id_arr = pa.array([job_id or ""], type=pa.string())
        task_name_arr = pa.array([task_name or ""], type=pa.string())
        payload_arr = pa.array([payload or b""], type=pa.binary())
        result_arr = pa.array([result or b""], type=pa.binary())
        error_arr = pa.array([error or ""], type=pa.string())
        status_arr = pa.array([status or ""], type=pa.string())
        
        batch = pa.record_batch(
            [message_type_arr, job_id_arr, task_name_arr, payload_arr, 
             result_arr, error_arr, status_arr],
            schema=schema
        )
        
        sink = BytesIO()
        writer = ipc.new_stream(sink, schema)
        writer.write_batch(batch)
        writer.close()
        return sink.getvalue()
    
    def _parse_message(self, data: bytes) -> Dict[str, Any]:
        """Parse Arrow-serialized message."""
        reader = ipc.open_stream(BytesIO(data))
        batch = reader.read_next_batch()
        
        message_type = batch["message_type"][0].as_py()
        job_id_str = batch["job_id"][0].as_py()
        task_name = batch["task_name"][0].as_py()
        payload = batch["payload"][0].as_py()
        result = batch["result"][0].as_py()
        error = batch["error"][0].as_py()
        status = batch["status"][0].as_py()
        
        return {
            "message_type": message_type,
            "job_id": uuid.UUID(job_id_str) if job_id_str else None,
            "task_name": task_name if task_name else None,
            "payload": bytes(payload) if payload else None,
            "result": bytes(result) if result else None,
            "error": error if error else None,
            "status": status if status else None,
        }
    
    def _send_message(self, message: bytes):
        """Send message to broker."""
        length = struct.pack("!Q", len(message))
        self.sock.sendall(length + message)
    
    def _receive_message(self) -> Optional[Dict[str, Any]]:
        """Receive message from broker."""
        # Read length
        length_data = self.sock.recv(8)
        if len(length_data) < 8:
            return None
        length = struct.unpack("!Q", length_data)[0]
        
        # Read message
        message_data = b""
        while len(message_data) < length:
            chunk = self.sock.recv(length - len(message_data))
            if not chunk:
                return None
            message_data += chunk
        
        return self._parse_message(message_data)
    
    def close(self):
        """Close connection to broker."""
        self.sock.close()


class BowProducer:
    """Client for submitting jobs to the broker."""
    
    def __init__(self, addr: str):
        """
        Connect to Bow broker as a producer.
        
        Args:
            addr: Broker address (e.g., "127.0.0.1:6379")
        """
        self.addr = addr
        self.sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        host, port = addr.split(":")
        self.sock.connect((host, int(port)))
    
    def submit_job(self, task_name: str, payload: bytes, priority: int = 0) -> uuid.UUID:
        """
        Submit a job to the broker.
        
        Args:
            task_name: Name of the task
            payload: Arrow-serialized job data
            priority: Job priority (higher = more important)
            
        Returns:
            Job UUID
        """
        job_id = uuid.uuid4()
        message = self._create_message(
            message_type="JobSubmit",
            job_id=str(job_id),
            task_name=task_name,
            payload=payload
        )
        self._send_message(message)
        
        # Wait for acknowledgment
        response = self._receive_message()
        if response and response.get("message_type") == "JobAck":
            return response.get("job_id")
        raise RuntimeError("Failed to submit job")
    
    def _create_message(self, message_type: str, job_id: Optional[str] = None,
                       task_name: Optional[str] = None, payload: Optional[bytes] = None,
                       result: Optional[bytes] = None, error: Optional[str] = None,
                       status: Optional[str] = None) -> bytes:
        """Create an Arrow-serialized message."""
        schema = pa.schema([
            pa.field("message_type", pa.string()),
            pa.field("job_id", pa.string()),
            pa.field("task_name", pa.string()),
            pa.field("payload", pa.binary()),
            pa.field("result", pa.binary()),
            pa.field("error", pa.string()),
            pa.field("status", pa.string()),
        ])
        
        message_type_arr = pa.array([message_type], type=pa.string())
        job_id_arr = pa.array([job_id or ""], type=pa.string())
        task_name_arr = pa.array([task_name or ""], type=pa.string())
        payload_arr = pa.array([payload or b""], type=pa.binary())
        result_arr = pa.array([result or b""], type=pa.binary())
        error_arr = pa.array([error or ""], type=pa.string())
        status_arr = pa.array([status or ""], type=pa.string())
        
        batch = pa.record_batch(
            [message_type_arr, job_id_arr, task_name_arr, payload_arr, 
             result_arr, error_arr, status_arr],
            schema=schema
        )
        
        sink = BytesIO()
        writer = ipc.new_stream(sink, schema)
        writer.write_batch(batch)
        writer.close()
        return sink.getvalue()
    
    def _parse_message(self, data: bytes) -> Dict[str, Any]:
        """Parse Arrow-serialized message."""
        reader = ipc.open_stream(BytesIO(data))
        batch = reader.read_next_batch()
        
        message_type = batch["message_type"][0].as_py()
        job_id_str = batch["job_id"][0].as_py()
        task_name = batch["task_name"][0].as_py()
        payload = batch["payload"][0].as_py()
        result = batch["result"][0].as_py()
        error = batch["error"][0].as_py()
        status = batch["status"][0].as_py()
        
        return {
            "message_type": message_type,
            "job_id": uuid.UUID(job_id_str) if job_id_str else None,
            "task_name": task_name if task_name else None,
            "payload": bytes(payload) if payload else None,
            "result": bytes(result) if result else None,
            "error": error if error else None,
            "status": status if status else None,
        }
    
    def _send_message(self, message: bytes):
        """Send message to broker."""
        length = struct.pack("!Q", len(message))
        self.sock.sendall(length + message)
    
    def _receive_message(self) -> Optional[Dict[str, Any]]:
        """Receive message from broker."""
        # Read length
        length_data = self.sock.recv(8)
        if len(length_data) < 8:
            return None
        length = struct.unpack("!Q", length_data)[0]
        
        # Read message
        message_data = b""
        while len(message_data) < length:
            chunk = self.sock.recv(length - len(message_data))
            if not chunk:
                return None
            message_data += chunk
        
        return self._parse_message(message_data)
    
    def close(self):
        """Close connection to broker."""
        self.sock.close()

