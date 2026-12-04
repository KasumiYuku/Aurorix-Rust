use std::time::Duration;

use bytes::Bytes;
use reqwest::Method;
use serde::Deserialize;

use crate::api::BotApi;
use crate::audit::AUDIT_PENDING_CODE;
use crate::error::{is_retryable, ApiError, BusinessError};
use crate::message::SendResult;

pub const EVENT_ID_RETRY_CODE: i32 = 40034025;
pub const EVENT_ID_RETRY_LIMIT: u32 = 3;
pub const DUPLICATE_CODE: i32 = 40054005;

const AUTH_HEADER: &str = "Authorization";

#[derive(Debug, Deserialize)]
struct Envelope {
    code: i32,
    #[serde(default)]
    message: String,
}

#[derive(Debug, Deserialize)]
struct AuditEnvelope {
    code: i32,
    #[serde(default)]
    message: String,
    #[serde(default)]
    data: AuditData,
}

#[derive(Debug, Default, Deserialize)]
struct AuditData {
    #[serde(default)]
    message_audit: Option<AuditInfo>,
}

#[derive(Debug, Deserialize)]
struct AuditInfo {
    #[serde(default)]
    audit_id: String,
}

pub fn parse_business_error(raw: &[u8]) -> Option<BusinessError> {
    let envelope: Envelope = serde_json::from_slice(raw).ok()?;
    if envelope.code == 0 {
        return None;
    }
    Some(BusinessError::new(envelope.code, envelope.message))
}

fn status_error(status: u16, raw: &[u8]) -> ApiError {
    match parse_business_error(raw) {
        Some(err) => ApiError::Platform(err),
        None => ApiError::Status {
            status,
            body: String::from_utf8_lossy(raw).to_string(),
        },
    }
}

impl BotApi {
    pub async fn do_bytes(
        &self,
        method: Method,
        url: &str,
        body: Option<Bytes>,
        timeout: Duration,
    ) -> Result<Bytes, ApiError> {
        match tokio::time::timeout(timeout, self.attempt(method, url, body)).await {
            Ok(result) => result,
            Err(_) => Err(ApiError::Timeout(format!("请求超时 {timeout:?}"))),
        }
    }

    async fn attempt(
        &self,
        method: Method,
        url: &str,
        body: Option<Bytes>,
    ) -> Result<Bytes, ApiError> {
        let mut refreshed = false;
        loop {
            let auth = self.auth_header().await?;
            let mut request = self
                .http()
                .request(method.clone(), url)
                .header(AUTH_HEADER, auth)
                .header("Content-Type", "application/json");
            if let Some(raw) = &body {
                request = request.body(raw.clone());
            }
            let response = request.send().await?;
            let status = response.status();
            let raw = response.bytes().await?;
            if status.is_success() {
                return Ok(raw);
            }
            let code = status.as_u16();
            if !refreshed && code == 401 {
                refreshed = true;
                self.invalidate_token();
                continue;
            }
            return Err(status_error(code, &raw));
        }
    }

    pub async fn post_multipart(
        &self,
        url: &str,
        fields: &[(String, String)],
        file: (&str, &str, &str, Bytes),
        timeout: Duration,
    ) -> Result<Bytes, ApiError> {
        let deadline = tokio::time::Instant::now() + timeout;
        let mut refreshed = false;
        loop {
            let auth = self.auth_header().await?;
            let (field, filename, mime_type, data) = file.clone();
            let mut form = reqwest::multipart::Form::new();
            for (name, value) in fields {
                form = form.text(name.clone(), value.clone());
            }
            let part = reqwest::multipart::Part::stream(data)
                .file_name(filename.to_string())
                .mime_str(mime_type)?;
            form = form.part(field.to_string(), part);
            let exchange = self
                .http()
                .post(url)
                .header(AUTH_HEADER, auth)
                .multipart(form)
                .send();
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            let response = match tokio::time::timeout(left, exchange).await {
                Ok(result) => result?,
                Err(_) => return Err(ApiError::Timeout(format!("分片上传超时 {timeout:?}"))),
            };
            let status = response.status();
            let raw = response.bytes().await?;
            if status.is_success() {
                return Ok(raw);
            }
            let code = status.as_u16();
            if !refreshed && code == 401 {
                refreshed = true;
                self.invalidate_token();
                continue;
            }
            return Err(status_error(code, &raw));
        }
    }

    pub async fn do_json_within(
        &self,
        method: Method,
        url: &str,
        body: Bytes,
        timeout: Duration,
    ) -> Result<Bytes, ApiError> {
        self.do_bytes(method, url, Some(body), timeout).await
    }

    pub async fn put_presigned(
        &self,
        url: &str,
        chunk: Bytes,
        mime_type: &str,
        timeout: Duration,
    ) -> Result<(), ApiError> {
        let mut request = self.http().put(url).body(chunk);
        if !mime_type.is_empty() {
            request = request.header("Content-Type", mime_type);
        }
        let response = match tokio::time::timeout(timeout, request.send()).await {
            Ok(Ok(response)) => response,
            Ok(Err(err)) => return Err(ApiError::Transport(err)),
            Err(_) => return Err(ApiError::Timeout(format!("分片上传超时 {timeout:?}"))),
        };
        let status = response.status();
        let raw = response.bytes().await?;
        if status.is_success() {
            return Ok(());
        }
        Err(status_error(status.as_u16(), &raw))
    }

    pub fn retry_allowed(&self, err: &ApiError, attempt: u32) -> bool {
        if err.is_duplicate() {
            return false;
        }
        if err.code() == Some(EVENT_ID_RETRY_CODE) {
            return attempt < EVENT_ID_RETRY_LIMIT;
        }
        if let Some(code) = err.code() {
            return is_retryable(code, self.retry_when().as_slice());
        }
        err.is_transient()
    }
}

pub(crate) fn parse_send_result(raw: &Bytes) -> Option<SendResult> {
    if raw.is_empty() {
        return Some(SendResult::default());
    }
    serde_json::from_slice(raw).ok()
}

pub(crate) fn audit_request(raw: &Bytes) -> Option<(String, String)> {
    let envelope: AuditEnvelope = serde_json::from_slice(raw).ok()?;
    if envelope.code != AUDIT_PENDING_CODE {
        return None;
    }
    let info = envelope.data.message_audit?;
    Some((envelope.message, info.audit_id))
}

pub(crate) fn classify_response(raw: &Bytes) -> Result<(SendResult, Option<String>), ApiError> {
    let parsed = parse_send_result(raw).unwrap_or_default();
    if let Some((_message, audit_id)) = audit_request(raw) {
        return Ok((parsed, Some(audit_id)));
    }
    match parse_business_error(raw) {
        Some(error) => Err(ApiError::Platform(error)),
        None => Ok((parsed, None)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn business_envelope_is_extracted() {
        let err = parse_business_error(br#"{"code":40034031,"message":"expired"}"#).unwrap();
        assert_eq!(err.code, 40034031);
        assert_eq!(err.message, "expired");
        assert!(err.is_passive_expired());
        assert!(parse_business_error(br#"{"code":0,"message":"ok"}"#).is_none());
        assert!(parse_business_error(b"not json").is_none());
    }

    #[test]
    fn status_error_prefers_business_code() {
        let platform = status_error(400, br#"{"code":40034025,"message":"event id invalid"}"#);
        assert_eq!(platform.code(), Some(40034025));
        let plain = status_error(502, b"bad gateway");
        match plain {
            ApiError::Status { status, body } => {
                assert_eq!(status, 502);
                assert_eq!(body, "bad gateway");
            }
            other => panic!("应回退到状态错误: {other}"),
        }
    }

    #[test]
    fn duplicate_code_is_its_own_kind() {
        let dup = ApiError::Platform(BusinessError::new(DUPLICATE_CODE, "重复"));
        assert!(dup.is_duplicate(), "40054005 必须单独归类");
        assert!(!dup.is_passive_expired(), "去重码不是被动过期");
        assert!(super::super::api::passive_gone(&dup) == false, "去重码不触发换锚");
    }

    #[test]
    fn transport_and_server_errors_are_transient() {
        let status = ApiError::Status {
            status: 503,
            body: String::new(),
        };
        assert!(status.is_transient(), "裸 5xx 必须可重试");
        let timeout = ApiError::Timeout("x".to_string());
        assert!(timeout.is_transient());
        let bad = ApiError::Status {
            status: 400,
            body: String::new(),
        };
        assert!(!bad.is_transient(), "4xx 不该重试");
        let rejected = ApiError::Platform(BusinessError::new(40034006, "内容违规"));
        assert!(!rejected.is_transient(), "内容违规绝不能重试");
    }

    #[test]
    fn send_result_and_audit_envelope_share_one_parse() {
        let ok = Bytes::from_static(br#"{"id":"m1","timestamp":"1"}"#);
        let parsed = parse_send_result(&ok).expect("解析");
        assert_eq!(parsed.id, "m1");
        assert!(audit_request(&ok).is_none(), "正常回执没有审核信息");
        let audit = Bytes::from(
            r#"{"code":304023,"message":"审核中","data":{"message_audit":{"audit_id":"a1"}}}"#
                .as_bytes(),
        );
        let (message, id) = audit_request(&audit).expect("审核回执");
        assert_eq!(message, "审核中");
        assert_eq!(id, "a1");
        assert!(parse_send_result(&Bytes::new()).is_some(), "空回执也当成功");
    }
}
