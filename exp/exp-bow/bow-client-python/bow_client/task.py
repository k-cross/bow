"""Task interface for Bow job system."""
from typing import TypeVar, Generic, Optional
import pyarrow as pa
import pyarrow.ipc as ipc
from io import BytesIO
import json

TInput = TypeVar('TInput')
TOutput = TypeVar('TOutput')


class Task(Generic[TInput, TOutput]):
    """Base class for tasks that can be executed."""
    
    def name(self) -> str:
        """Return the name of this task."""
        raise NotImplementedError
    
    def execute(self, input_data: TInput) -> TOutput:
        """
        Execute the task.
        
        Args:
            input_data: Input data for the task
            
        Returns:
            Output data from the task
        """
        raise NotImplementedError


def serialize_to_arrow(data: dict) -> bytes:
    """
    Serialize Python dict to Arrow format.
    
    Args:
        data: Dictionary to serialize
        
    Returns:
        Arrow-serialized bytes
    """
    json_bytes = json.dumps(data).encode()
    schema = pa.schema([pa.field("data", pa.binary())])
    array = pa.array([json_bytes], type=pa.binary())
    batch = pa.record_batch([array], schema=schema)
    
    sink = BytesIO()
    writer = ipc.new_stream(sink, schema)
    writer.write_batch(batch)
    writer.close()
    return sink.getvalue()


def deserialize_from_arrow(data: bytes) -> dict:
    """
    Deserialize Arrow format to Python dict.
    
    Args:
        data: Arrow-serialized bytes
        
    Returns:
        Deserialized dictionary
    """
    reader = ipc.open_stream(BytesIO(data))
    batch = reader.read_next_batch()
    json_bytes = batch["data"][0].as_py()
    return json.loads(json_bytes)

