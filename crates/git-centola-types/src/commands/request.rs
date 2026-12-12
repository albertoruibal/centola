use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct RequestId(pub u64);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandEnvelope {
    pub request_id: RequestId,
    pub command: Command,
}

impl CommandEnvelope {
    pub fn new(request_id: RequestId, command: Command) -> Self {
        Self {
            request_id,
            command,
        }
    }
}
