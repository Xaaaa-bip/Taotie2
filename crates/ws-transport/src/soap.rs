//! SOAP envelope wrapping for ASMX/SOAP C# payloads.
//!
//! When the shell URL ends in `.asmx` (or the profile selects a SOAP carrier), the
//! request body produced by `ProfileChannel` (profile chain-encoded bytes) is wrapped
//! inside a SOAP 1.1 body as base64 text; the server returns base64 inside
//! `<{method}Result>...</{method}Result>` which is unwrapped back into the raw channel
//! bytes for the response codec.
//!
//! The method name is derived from the profile bind key (`soap_method_name`), exactly
//! like the generated ASMX/SOAP payload templates.

use ws_traffic::{soap_method_name, C2Profile};

pub const SOAP_NAMESPACE: &str = "http://tempuri.org/";

pub struct SoapWrap {
    method: String,
}

impl SoapWrap {
    pub fn from_profile(profile: &C2Profile) -> Self {
        Self::from_profile_with_bind_key(profile, "")
    }

    /// Same as [`Self::from_profile`] but falls back to the shell's bind password when the
    /// profile has no `staticVars.bindKey`, mirroring the generator's key resolution so the
    /// WebMethod name matches the generated ASMX/SOAP payload.
    pub fn from_profile_with_bind_key(profile: &C2Profile, fallback_bind_key: &str) -> Self {
        let mut bind = profile.keys.bind_key.clone();
        if bind.trim().is_empty() {
            bind = fallback_bind_key.trim().to_string();
        }
        if bind.is_empty() {
            bind = "wsnext-bind-key!".to_string();
        }
        Self {
            method: soap_method_name(&bind),
        }
    }

    pub fn method(&self) -> &str {
        &self.method
    }

    /// Wrap raw channel bytes into a SOAP 1.1 request body.
    pub fn wrap_request(&self, encoded: &[u8]) -> Vec<u8> {
        let b64 = ws_core::encoding::b64_encode(encoded);
        let body = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n\
             <soap:Envelope xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" \
             xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\" \
             xmlns:soap=\"http://schemas.xmlsoap.org/soap/envelope/\">\r\n  \
             <soap:Body>\r\n    \
             <{m} xmlns=\"{ns}\">\r\n      \
             <{m}>{b64}</{m}>\r\n    \
             </{m}>\r\n  \
             </soap:Body>\r\n\
             </soap:Envelope>",
            m = self.method,
            ns = SOAP_NAMESPACE,
            b64 = b64
        );
        body.into_bytes()
    }

    /// Extract the channel bytes from a SOAP response body:
    /// `[{method}Result]base64[/{method}Result]`.
    pub fn unwrap_response(&self, body: &[u8]) -> ws_core::Result<Vec<u8>> {
        let text = ws_core::encoding::decode_text(body, ws_core::model::TextEncoding::Auto);
        let open_candidates = [
            format!("<{}Result>", self.method),
            format!("<{}Result ", self.method),
        ];
        let close = format!("</{}Result>", self.method);
        let mut start = None;
        for open in &open_candidates {
            if let Some(pos) = text.find(open.as_str()) {
                let after = pos + open.len();
                if open.ends_with('>') {
                    start = Some(after);
                } else if let Some(gt) = text[after..].find('>') {
                    start = Some(after + gt + 1);
                }
                break;
            }
        }
        let start = start.ok_or_else(|| {
            ws_core::WsError::Codec(format!(
                "SOAP response missing <{}Result> element",
                self.method
            ))
        })?;
        let end = text[start..]
            .find(close.as_str())
            .map(|p| start + p)
            .ok_or_else(|| {
                ws_core::WsError::Codec(format!(
                    "SOAP response missing </{}Result> element",
                    self.method
                ))
            })?;
        let b64: String = text[start..end]
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        ws_core::encoding::b64_decode(&b64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ws_traffic::C2Profile;

    const PROFILE_YAML: &str = r#"name: default_json
requestEncryptionChain: "xor->base64"
responseDecryptionChain: "base64"
request:
  requestMethod: POST
  requestBody: "@@@CHANNEL"
response:
  responseCode: 200
  responseBody: "@@@CHANNEL"
"#;

    #[test]
    fn wrap_and_unwrap_roundtrip() {
        let profile = C2Profile::parse("default_json", PROFILE_YAML).unwrap();
        let soap = SoapWrap::from_profile_with_bind_key(&profile, "wsnext-bind-key!");
        assert_eq!(
            soap.method(),
            ws_traffic::soap_method_name("wsnext-bind-key!")
        );
        assert!(soap.method().starts_with("op_"));
        let wrapped = soap.wrap_request(b"hello world");
        let text = String::from_utf8(wrapped.clone()).unwrap();
        assert!(text.contains(&format!(
            "<{} xmlns=\"http://tempuri.org/\">",
            soap.method()
        )));
        assert!(text.contains(&format!(
            "<{}>aGVsbG8gd29ybGQ=</{}>",
            soap.method(),
            soap.method()
        )));
        let resp = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?><soap:Envelope xmlns:soap=\"http://schemas.xmlsoap.org/soap/envelope/\"><soap:Body><{m}Response xmlns=\"http://tempuri.org/\"><{m}Result>aGVsbG8gd29ybGQ=</{m}Result></{m}Response></soap:Body></soap:Envelope>",
            m = soap.method()
        );
        let out = soap.unwrap_response(resp.as_bytes()).unwrap();
        assert_eq!(out, b"hello world");
    }

    #[test]
    fn method_name_sanitized_and_missing_result_errors() {
        assert!(ws_traffic::soap_method_name("wsnext-bind-key!").starts_with("op_"));
        assert_eq!(ws_traffic::soap_method_name("normal-bind!"), "normal_bind");
        assert_eq!(ws_traffic::soap_method_name(""), "wsnext");
        assert_eq!(ws_traffic::soap_method_name("1abc"), "_1abc");
        let profile = C2Profile::parse("default_json", PROFILE_YAML).unwrap();
        let soap = SoapWrap::from_profile(&profile);
        assert!(soap.unwrap_response(b"<html>error</html>").is_err());
    }
}
