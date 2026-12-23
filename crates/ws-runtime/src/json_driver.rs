use async_trait::async_trait;

use ws_core::Result;
use ws_protocol::json_wire;

use crate::operation::{Operation, OperationResult};
use crate::traits::{RuntimeDriver, ShellClient};

/// Generic JSON `Operation` <-> `OperationResult` driver (used by loopback mocks
/// and generic JSON endpoints).
pub struct JsonDriver;

#[async_trait]
impl RuntimeDriver for JsonDriver {
    async fn execute(&self, client: &ShellClient, op: Operation) -> Result<OperationResult> {
        let request = json_wire::encode_request(&op)?;
        let response = client.roundtrip(&request).await?;
        let result: OperationResult = json_wire::decode_response(&response)?;
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use ws_protocol::json_wire;

    use crate::operation::{BasicInfo, Operation, OperationResult};

    #[test]
    fn json_wire_matches_operation_and_result_bytes() {
        let op = Operation::Cmd {
            command: "id".into(),
        };
        let via_wire = json_wire::encode_request(&op).unwrap();
        let via_serde = serde_json::to_vec(&op).unwrap();
        assert_eq!(via_wire, via_serde);
        assert_eq!(
            json_wire::decode_request::<Operation>(&via_wire).unwrap(),
            op
        );

        let frame = json_wire::decode_frame(&via_wire).unwrap();
        assert_eq!(frame.op, "cmd");

        let res = OperationResult::Basic(BasicInfo {
            os: "linux".into(),
            user: "www-data".into(),
            arch: "x86_64".into(),
            hostname: "host".into(),
        });
        let res_bytes = json_wire::encode_response(&res).unwrap();
        assert_eq!(res_bytes, serde_json::to_vec(&res).unwrap());
        assert_eq!(
            json_wire::decode_response::<OperationResult>(&res_bytes).unwrap(),
            res
        );
    }
}
