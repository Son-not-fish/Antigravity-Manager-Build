use crate::models::{Account, AccountBanInfo, AccountProbeState, AntigravityAccessInfo, TokenData};
use crate::modules::{account, config, logger, oauth, quota};
use futures::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use std::time::Duration;

const LOAD_CODE_ASSIST_ENDPOINTS: [&str; 3] = [
    "https://daily-cloudcode-pa.googleapis.com/v1internal:loadCodeAssist",
    "https://daily-cloudcode-pa.sandbox.googleapis.com/v1internal:loadCodeAssist",
    "https://cloudcode-pa.googleapis.com/v1internal:loadCodeAssist",
];

const ONBOARD_USER_ENDPOINTS: [&str; 2] = [
    "https://daily-cloudcode-pa.googleapis.com/v1internal:onboardUser",
    "https://cloudcode-pa.googleapis.com/v1internal:onboardUser",
];

const QUOTA_SUMMARY_ENDPOINTS: [&str; 2] = [
    "https://daily-cloudcode-pa.googleapis.com/v1internal:retrieveUserQuotaSummary",
    "https://daily-cloudcode-pa.sandbox.googleapis.com/v1internal:retrieveUserQuotaSummary",
];

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CheckAntigravityAccessRequest {
    #[serde(default, alias = "accountIds")]
    pub account_ids: Option<Vec<String>>,
    /// 是否同时执行数据面 `v1internal:generateContent` 最小探针以识别控制面 200 的隐藏 TOS 封禁（默认 true）
    #[serde(default, alias = "deepProbe")]
    pub deep_probe: Option<bool>,
    /// 对“可激活但尚未完成首次 Onboarding”的新号，是否自动调用 `onboardUser` 激活默认档位（默认 false）
    #[serde(default, alias = "autoOnboard")]
    pub auto_onboard: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AntigravityAccessProgressEvent {
    pub current: usize,
    pub total: usize,
    pub eligible_count: usize,
    pub ineligible_count: usize,
    pub unknown_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_email: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AntigravityAccessItemResult {
    pub account_id: String,
    pub email: String,
    pub access: AntigravityAccessInfo,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AntigravityAccessCheckResult {
    pub total_checked: usize,
    pub eligible_count: usize,
    pub ineligible_count: usize,
    pub tos_banned_count: usize,
    pub validation_required_count: usize,
    pub restricted_count: usize,
    pub token_invalid_count: usize,
    pub unknown_count: usize,
    pub items: Vec<AntigravityAccessItemResult>,
}

#[derive(Debug, Clone, Default)]
struct ParsedIneligibleTier {
    reason_code: Option<String>,
    reason_message: Option<String>,
    tier_id: Option<String>,
    validation_url: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct ParsedLoadCodeAssist {
    project_id: Option<String>,
    paid_tier_id: Option<String>,
    current_tier_id: Option<String>,
    allowed_tier_ids: Vec<String>,
    default_allowed_tier_id: Option<String>,
    ineligible_tiers: Vec<ParsedIneligibleTier>,
}

async fn build_standard_client(account_id: Option<&str>, timeout_secs: u64) -> rquest::Client {
    if let Some(pool) = crate::proxy::proxy_pool::get_global_proxy_pool() {
        pool.get_effective_standard_client(account_id, timeout_secs)
            .await
    } else if timeout_secs > 15 {
        crate::utils::http::get_long_standard_client()
    } else {
        crate::utils::http::get_standard_client()
    }
}

fn extract_first_https_url(text: &str) -> Option<String> {
    let start = text.find("https://")?;
    let rest = &text[start..];
    let end = rest
        .find(|c: char| {
            c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')' | ']' | '}' | '\\')
        })
        .unwrap_or(rest.len());
    let candidate = rest[..end].trim_end_matches(|c: char| matches!(c, '.' | ',' | ';'));
    if candidate.len() > "https://".len() {
        Some(candidate.to_string())
    } else {
        None
    }
}

fn extract_project_id_value(val: &serde_json::Value) -> Option<String> {
    if let Some(s) = val.as_str().map(str::trim).filter(|s| !s.is_empty()) {
        return Some(s.to_string());
    }
    if let Some(obj) = val.as_object() {
        for key in ["id", "projectId", "project_id"] {
            if let Some(s) = obj
                .get(key)
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return Some(s.to_string());
            }
        }
    }
    None
}

fn extract_tier_id(val: &serde_json::Value) -> Option<String> {
    let obj = val.as_object()?;
    for key in ["id", "slug", "name", "quotaTier"] {
        if let Some(s) = obj
            .get(key)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(s.to_string());
        }
    }
    None
}

fn parse_load_code_assist_json(val: &serde_json::Value) -> ParsedLoadCodeAssist {
    let project_id = val
        .get("cloudaicompanionProject")
        .and_then(extract_project_id_value);
    let paid_tier_id = val.get("paidTier").and_then(extract_tier_id);
    let current_tier_id = val.get("currentTier").and_then(extract_tier_id);

    let mut allowed_tier_ids = Vec::new();
    let mut default_allowed_tier_id = None;
    if let Some(arr) = val.get("allowedTiers").and_then(|v| v.as_array()) {
        for entry in arr {
            if let Some(tid) = extract_tier_id(entry) {
                let is_def = entry
                    .get("isDefault")
                    .or_else(|| entry.get("is_default"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if is_def && default_allowed_tier_id.is_none() {
                    default_allowed_tier_id = Some(tid.clone());
                }
                allowed_tier_ids.push(tid);
            }
        }
    }
    if default_allowed_tier_id.is_none() {
        default_allowed_tier_id = allowed_tier_ids.first().cloned();
    }

    let mut ineligible_tiers = Vec::new();
    if let Some(arr) = val.get("ineligibleTiers").and_then(|v| v.as_array()) {
        for entry in arr {
            let reason_code = entry
                .get("reasonCode")
                .or_else(|| entry.get("reason_code"))
                .or_else(|| entry.get("code"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let reason_message = entry
                .get("reasonMessage")
                .or_else(|| entry.get("reason_message"))
                .or_else(|| entry.get("message"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let tier_id = entry
                .get("tierId")
                .or_else(|| entry.get("tier_id"))
                .or_else(|| entry.get("tierName"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let validation_url = entry
                .get("validationUrl")
                .or_else(|| entry.get("validation_url"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| {
                    reason_message
                        .as_deref()
                        .and_then(extract_first_https_url)
                });
            ineligible_tiers.push(ParsedIneligibleTier {
                reason_code,
                reason_message,
                tier_id,
                validation_url,
            });
        }
    }

    ParsedLoadCodeAssist {
        project_id,
        paid_tier_id,
        current_tier_id,
        allowed_tier_ids,
        default_allowed_tier_id,
        ineligible_tiers,
    }
}

fn is_permanent_oauth_failure(err: &str) -> bool {
    let lower = err.to_lowercase();
    lower.contains("invalid_grant")
        || lower.contains("unauthorized_client")
        || lower.contains("invalid_client")
        || lower.contains("expired or revoked")
        || lower.contains("token has been revoked")
        || lower.contains("account has been deleted")
        || lower.contains("user_disabled")
}

/// 根据 `ineligibleTiers` 的 reasonCode 与 reasonMessage 精确归类无反重力权限的具体原因
fn classify_ineligible_tiers(
    entries: &[ParsedIneligibleTier],
    now: i64,
) -> AntigravityAccessInfo {
    let first_code = entries.iter().find_map(|e| e.reason_code.clone());
    let first_msg = entries.iter().find_map(|e| e.reason_message.clone());
    let first_val_url = entries.iter().find_map(|e| e.validation_url.clone());

    let combined = entries
        .iter()
        .map(|e| {
            format!(
                "{} {} {}",
                e.reason_code.as_deref().unwrap_or(""),
                e.reason_message.as_deref().unwrap_or(""),
                e.tier_id.as_deref().unwrap_or("")
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();

    let (status, fallback_code, fallback_msg) = if first_val_url.is_some()
        || combined.contains("validation")
        || combined.contains("verify")
    {
        (
            "validation_required",
            "VALIDATION_REQUIRED",
            "账号需完成 Google 人机或手机号验证后才可登录反重力",
        )
    } else if combined.contains("tos_violation")
        || combined.contains("suspended")
        || combined.contains("banned")
        || combined.contains("abuse")
    {
        (
            "tos_banned",
            "TOS_VIOLATION",
            "账号因违反服务条款已被上游封禁反重力权限",
        )
    } else if combined.contains("age")
        || combined.contains("underage")
        || combined.contains("minor")
        || combined.contains("under_18")
        || combined.contains("18")
    {
        (
            "age_restricted",
            "INELIGIBLE_AGE",
            "账号年龄未满 18 岁或未通过年龄验证，无反重力使用资格",
        )
    } else if combined.contains("location")
        || combined.contains("region")
        || combined.contains("country")
        || combined.contains("territory")
        || combined.contains("geo")
    {
        (
            "region_restricted",
            "UNSUPPORTED_LOCATION",
            "账号归属国家/地区或当前出口 IP 所在地区不支持反重力服务",
        )
    } else if combined.contains("workspace")
        || combined.contains("dasher")
        || combined.contains("admin")
        || combined.contains("organization")
        || combined.contains("domain")
        || combined.contains("license")
        || combined.contains("managed_user")
    {
        (
            "workspace_restricted",
            "WORKSPACE_RESTRICTED",
            "Google Workspace 企业/组织管理员未开启该账号的反重力或 Gemini Code Assist 权限",
        )
    } else {
        (
            "ineligible",
            "NOT_ELIGIBLE",
            "账号无反重力登录与使用资格（loadCodeAssist 未分配任何可用档位）",
        )
    };

    AntigravityAccessInfo {
        eligible: false,
        status: status.to_string(),
        reason_code: Some(first_code.unwrap_or_else(|| fallback_code.to_string())),
        reason_message: Some(first_msg.unwrap_or_else(|| fallback_msg.to_string())),
        tier_id: None,
        project_id: None,
        validation_url: first_val_url,
        appeal_url: None,
        data_plane_verified: false,
        checked_at: now,
    }
}

/// 根据控制面（`loadCodeAssist` / `retrieveUserQuotaSummary`）返回的 `403` 响应体精确归类拒绝原因
pub(crate) fn classify_403_access_denial(
    raw_body: &str,
    tier_id: Option<String>,
    project_id: Option<String>,
    now: i64,
) -> AntigravityAccessInfo {
    if let Some(ban_info) = AccountBanInfo::classify_upstream(403, raw_body) {
        return AntigravityAccessInfo {
            eligible: false,
            status: "tos_banned".to_string(),
            reason_code: Some(ban_info.code),
            reason_message: Some(ban_info.message),
            tier_id,
            project_id,
            validation_url: None,
            appeal_url: ban_info.appeal_url,
            data_plane_verified: false,
            checked_at: now,
        };
    }

    let lower = raw_body.to_lowercase();
    let extracted_url = extract_first_https_url(raw_body);
    let concise_msg = serde_json::from_str::<serde_json::Value>(raw_body)
        .ok()
        .and_then(|v| {
            v.pointer("/error/message")
                .and_then(|m| m.as_str())
                .or_else(|| v.get("message").and_then(|m| m.as_str()))
                .map(str::to_string)
        })
        .unwrap_or_else(|| raw_body.trim().chars().take(260).collect());

    if lower.contains("validation_required")
        || lower.contains("validation_url")
        || lower.contains("verify your account")
        || lower.contains("further action is required")
    {
        return AntigravityAccessInfo {
            eligible: false,
            status: "validation_required".to_string(),
            reason_code: Some("VALIDATION_REQUIRED".to_string()),
            reason_message: Some(if concise_msg.is_empty() {
                "账号触发风控验证，需完成验证后才可使用反重力".to_string()
            } else {
                concise_msg
            }),
            tier_id,
            project_id,
            validation_url: extracted_url,
            appeal_url: None,
            data_plane_verified: false,
            checked_at: now,
        };
    }

    if lower.contains("user location")
        || lower.contains("location is not supported")
        || lower.contains("location not supported")
        || lower.contains("unsupported_location")
        || lower.contains("region is not supported")
    {
        return AntigravityAccessInfo {
            eligible: false,
            status: "region_restricted".to_string(),
            reason_code: Some("UNSUPPORTED_LOCATION".to_string()),
            reason_message: Some(if concise_msg.is_empty() {
                "当前出口地区或账号归属地区不支持反重力服务".to_string()
            } else {
                concise_msg
            }),
            tier_id,
            project_id,
            validation_url: None,
            appeal_url: None,
            data_plane_verified: false,
            checked_at: now,
        };
    }

    if lower.contains("underage")
        || lower.contains("age requirement")
        || lower.contains("ineligible_age")
    {
        return AntigravityAccessInfo {
            eligible: false,
            status: "age_restricted".to_string(),
            reason_code: Some("INELIGIBLE_AGE".to_string()),
            reason_message: Some(concise_msg),
            tier_id,
            project_id,
            validation_url: None,
            appeal_url: None,
            data_plane_verified: false,
            checked_at: now,
        };
    }

    if lower.contains("administrator")
        || lower.contains("workspace")
        || lower.contains("organization")
        || lower.contains("domain policy")
    {
        return AntigravityAccessInfo {
            eligible: false,
            status: "workspace_restricted".to_string(),
            reason_code: Some("WORKSPACE_RESTRICTED".to_string()),
            reason_message: Some(concise_msg),
            tier_id,
            project_id,
            validation_url: None,
            appeal_url: None,
            data_plane_verified: false,
            checked_at: now,
        };
    }

    if lower.contains("not eligible for antigravity")
        || lower.contains("not eligible for gemini code assist")
        || lower.contains("ineligible")
    {
        return AntigravityAccessInfo {
            eligible: false,
            status: "ineligible".to_string(),
            reason_code: Some("NOT_ELIGIBLE".to_string()),
            reason_message: Some(if concise_msg.is_empty() {
                "账号无反重力使用资格（Not eligible for Antigravity）".to_string()
            } else {
                concise_msg
            }),
            tier_id,
            project_id,
            validation_url: None,
            appeal_url: None,
            data_plane_verified: false,
            checked_at: now,
        };
    }

    AntigravityAccessInfo {
        eligible: false,
        status: "ineligible".to_string(),
        reason_code: Some("PERMISSION_DENIED_403".to_string()),
        reason_message: Some(if concise_msg.is_empty() {
            "上游返回 403 PERMISSION_DENIED，拒绝访问反重力服务".to_string()
        } else {
            concise_msg
        }),
        tier_id,
        project_id,
        validation_url: extracted_url,
        appeal_url: None,
        data_plane_verified: false,
        checked_at: now,
    }
}

enum LoadCodeAssistProbeResult {
    Parsed(ParsedLoadCodeAssist),
    Unauthorized,
    Forbidden(String),
    TransientError(String),
}

async fn call_load_code_assist(
    client: &rquest::Client,
    access_token: &str,
    endpoints: &[&str],
) -> LoadCodeAssistProbeResult {
    let payload = json!({
        "metadata": {
            "ideType": "ANTIGRAVITY"
        }
    });
    let ua = crate::constants::current_egress_user_agent();
    let mut last_err = "loadCodeAssist 所有端点请求失败".to_string();

    for ep_url in endpoints {
        let send_res = client
            .post(*ep_url)
            .timeout(Duration::from_secs(15))
            .bearer_auth(access_token)
            .header(rquest::header::CONTENT_TYPE, "application/json")
            .header(rquest::header::USER_AGENT, ua.as_str())
            .json(&payload)
            .send()
            .await;

        match send_res {
            Ok(resp) => {
                let status = resp.status();
                let body_text = resp.text().await.unwrap_or_default();

                if status == rquest::StatusCode::UNAUTHORIZED {
                    return LoadCodeAssistProbeResult::Unauthorized;
                }
                if status == rquest::StatusCode::FORBIDDEN {
                    return LoadCodeAssistProbeResult::Forbidden(body_text);
                }
                if status.is_success() {
                    match serde_json::from_str::<serde_json::Value>(&body_text) {
                        Ok(val) => {
                            return LoadCodeAssistProbeResult::Parsed(parse_load_code_assist_json(
                                &val,
                            ));
                        }
                        Err(e) => {
                            last_err = format!("解析 loadCodeAssist 响应失败: {}", e);
                            continue;
                        }
                    }
                }
                last_err = format!("HTTP {}: {}", status.as_u16(), body_text.chars().take(200).collect::<String>());
            }
            Err(e) => {
                last_err = format!("请求 loadCodeAssist 网络错误: {}", e);
            }
        }
    }

    LoadCodeAssistProbeResult::TransientError(last_err)
}

async fn try_onboard_default_tier(
    client: &rquest::Client,
    access_token: &str,
    tier_id: &str,
    endpoints: &[&str],
) -> Option<String> {
    let payload = json!({
        "tierId": tier_id,
        "metadata": {
            "ideType": "ANTIGRAVITY"
        }
    });
    let ua = crate::constants::current_egress_user_agent();

    for ep_url in endpoints {
        if let Ok(resp) = client
            .post(*ep_url)
            .timeout(Duration::from_secs(15))
            .bearer_auth(access_token)
            .header(rquest::header::CONTENT_TYPE, "application/json")
            .header(rquest::header::USER_AGENT, ua.as_str())
            .json(&payload)
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(val) = resp.json::<serde_json::Value>().await {
                    let pid = val
                        .pointer("/response/cloudaicompanionProject")
                        .and_then(extract_project_id_value)
                        .or_else(|| {
                            val.get("cloudaicompanionProject")
                                .and_then(extract_project_id_value)
                        });
                    return pid.or_else(|| Some(String::new()));
                }
            }
        }
    }
    None
}

async fn check_quota_summary_403(
    client: &rquest::Client,
    access_token: &str,
    project_id: Option<&str>,
    endpoints: &[&str],
) -> Option<String> {
    let payload = match project_id.filter(|p| !p.trim().is_empty()) {
        Some(pid) => json!({ "project": pid }),
        None => json!({}),
    };
    let ua = crate::constants::current_egress_user_agent();

    for ep_url in endpoints {
        match client
            .post(*ep_url)
            .timeout(Duration::from_secs(12))
            .bearer_auth(access_token)
            .header(rquest::header::CONTENT_TYPE, "application/json")
            .header(rquest::header::USER_AGENT, ua.as_str())
            .json(&payload)
            .send()
            .await
        {
            Ok(resp) => {
                let status = resp.status();
                if status == rquest::StatusCode::FORBIDDEN {
                    let body = resp.text().await.unwrap_or_default();
                    return Some(body);
                }
                if status.is_success() {
                    return None;
                }
            }
            Err(_) => continue,
        }
    }
    None
}

async fn refresh_token_forced(acc: &Account) -> Result<TokenData, String> {
    let resp = oauth::refresh_access_token_with_client(
        &acc.token.refresh_token,
        Some(&acc.id),
        acc.token.oauth_client_key.as_deref(),
    )
    .await?;

    let client_key = acc
        .token
        .oauth_client_key
        .clone()
        .or(resp.oauth_client_key);
    Ok(TokenData::new(
        resp.access_token,
        acc.token.refresh_token.clone(),
        resp.expires_in,
        acc.token.email.clone().or_else(|| Some(acc.email.clone())),
        acc.token.project_id.clone(),
        None,
        acc.token.is_gcp_tos,
        resp.id_token.or_else(|| acc.token.id_token.clone()),
    )
    .with_oauth_client_key(client_key))
}

#[derive(Debug, Clone)]
enum AccessLockSyncAction {
    MarkBanned(AccountBanInfo),
    ClearBan,
    MarkValidationBlocked(String),
}

struct SingleAccountProbeOutput {
    account_id: String,
    email: String,
    access: AntigravityAccessInfo,
    refreshed_token: Option<TokenData>,
    ban_action: Option<AccessLockSyncAction>,
}

/// 检测单个账号是否拥有反重力（Antigravity）登录与使用权限
async fn probe_single_account_access(
    acc: Account,
    deep_probe: bool,
    auto_onboard: bool,
) -> SingleAccountProbeOutput {
    let now = chrono::Utc::now().timestamp();
    if acc.token.refresh_token.trim().is_empty() {
        return SingleAccountProbeOutput {
            account_id: acc.id,
            email: acc.email,
            access: AntigravityAccessInfo {
                eligible: false,
                status: "token_invalid".to_string(),
                reason_code: Some("MISSING_REFRESH_TOKEN".to_string()),
                reason_message: Some("本地账号缺少 refresh_token，无法换取登录凭证".to_string()),
                tier_id: None,
                project_id: None,
                validation_url: None,
                appeal_url: None,
                data_plane_verified: false,
                checked_at: now,
            },
            refreshed_token: None,
            ban_action: None,
        };
    }

    // 第 1 层：OAuth Token 有效性核验
    let mut active_token = if acc.token.access_token.trim().is_empty() {
        match refresh_token_forced(&acc).await {
            Ok(tok) => tok,
            Err(err) => {
                let is_perm = is_permanent_oauth_failure(&err);
                return SingleAccountProbeOutput {
                    account_id: acc.id,
                    email: acc.email,
                    access: AntigravityAccessInfo {
                        eligible: false,
                        status: if is_perm {
                            "token_invalid".to_string()
                        } else {
                            "unknown".to_string()
                        },
                        reason_code: Some(if is_perm {
                            "INVALID_GRANT".to_string()
                        } else {
                            "OAUTH_NETWORK_ERROR".to_string()
                        }),
                        reason_message: Some(err),
                        tier_id: None,
                        project_id: None,
                        validation_url: None,
                        appeal_url: None,
                        data_plane_verified: false,
                        checked_at: now,
                    },
                    refreshed_token: None,
                    ban_action: None,
                };
            }
        }
    } else {
        match oauth::ensure_fresh_token(&acc.token, Some(&acc.id)).await {
            Ok(tok) => tok,
            Err(err) => {
                let is_perm = is_permanent_oauth_failure(&err);
                return SingleAccountProbeOutput {
                    account_id: acc.id,
                    email: acc.email,
                    access: AntigravityAccessInfo {
                        eligible: false,
                        status: if is_perm {
                            "token_invalid".to_string()
                        } else {
                            "unknown".to_string()
                        },
                        reason_code: Some(if is_perm {
                            "INVALID_GRANT".to_string()
                        } else {
                            "OAUTH_NETWORK_ERROR".to_string()
                        }),
                        reason_message: Some(err),
                        tier_id: None,
                        project_id: None,
                        validation_url: None,
                        appeal_url: None,
                        data_plane_verified: false,
                        checked_at: now,
                    },
                    refreshed_token: None,
                    ban_action: None,
                };
            }
        }
    };

    let client = build_standard_client(Some(&acc.id), 15).await;

    // 第 2 层：控制面 `v1internal:loadCodeAssist` 客户端登录准入检测（遇到 401 自动强制刷新一次）
    let mut lca_outcome = call_load_code_assist(
        &client,
        &active_token.access_token,
        &LOAD_CODE_ASSIST_ENDPOINTS,
    )
    .await;

    if matches!(lca_outcome, LoadCodeAssistProbeResult::Unauthorized) {
        match refresh_token_forced(&acc).await {
            Ok(fresh) => {
                active_token = fresh;
                lca_outcome = call_load_code_assist(
                    &client,
                    &active_token.access_token,
                    &LOAD_CODE_ASSIST_ENDPOINTS,
                )
                .await;
            }
            Err(err) => {
                let is_perm = is_permanent_oauth_failure(&err);
                return SingleAccountProbeOutput {
                    account_id: acc.id,
                    email: acc.email,
                    access: AntigravityAccessInfo {
                        eligible: false,
                        status: if is_perm {
                            "token_invalid".to_string()
                        } else {
                            "unknown".to_string()
                        },
                        reason_code: Some("UNAUTHORIZED_401".to_string()),
                        reason_message: Some(err),
                        tier_id: None,
                        project_id: None,
                        validation_url: None,
                        appeal_url: None,
                        data_plane_verified: false,
                        checked_at: now,
                    },
                    refreshed_token: None,
                    ban_action: None,
                };
            }
        }
    }

    let token_changed = active_token.access_token != acc.token.access_token;

    let parsed = match lca_outcome {
        LoadCodeAssistProbeResult::Parsed(p) => p,
        LoadCodeAssistProbeResult::Unauthorized => {
            return SingleAccountProbeOutput {
                account_id: acc.id,
                email: acc.email,
                access: AntigravityAccessInfo {
                    eligible: false,
                    status: "token_invalid".to_string(),
                    reason_code: Some("UNAUTHORIZED_401".to_string()),
                    reason_message: Some(
                        "OAuth Access Token 被反重力控制面拒绝 (401 Unauthorized)".to_string(),
                    ),
                    tier_id: None,
                    project_id: None,
                    validation_url: None,
                    appeal_url: None,
                    data_plane_verified: false,
                    checked_at: now,
                },
                refreshed_token: if token_changed {
                    Some(active_token)
                } else {
                    None
                },
                ban_action: None,
            };
        }
        LoadCodeAssistProbeResult::Forbidden(body) => {
            let denied = classify_403_access_denial(&body, None, None, now);
            let ban_act = if denied.status == "tos_banned" {
                AccountBanInfo::classify_upstream(403, &body).map(AccessLockSyncAction::MarkBanned)
            } else if denied.status == "validation_required" {
                Some(AccessLockSyncAction::MarkValidationBlocked(body))
            } else {
                None
            };
            return SingleAccountProbeOutput {
                account_id: acc.id,
                email: acc.email,
                access: denied,
                refreshed_token: if token_changed {
                    Some(active_token)
                } else {
                    None
                },
                ban_action: ban_act,
            };
        }
        LoadCodeAssistProbeResult::TransientError(err) => {
            return SingleAccountProbeOutput {
                account_id: acc.id,
                email: acc.email,
                access: AntigravityAccessInfo {
                    eligible: false,
                    status: "unknown".to_string(),
                    reason_code: Some("UPSTREAM_UNREACHABLE".to_string()),
                    reason_message: Some(err),
                    tier_id: None,
                    project_id: acc.token.project_id.clone(),
                    validation_url: None,
                    appeal_url: None,
                    data_plane_verified: false,
                    checked_at: now,
                },
                refreshed_token: if token_changed {
                    Some(active_token)
                } else {
                    None
                },
                ban_action: None,
            };
        }
    };

    // 解析 loadCodeAssist 200 返回的档位与资格信息
    let mut resolved_project_id = parsed
        .project_id
        .clone()
        .or_else(|| acc.token.project_id.clone());
    let mut resolved_tier_id = parsed
        .paid_tier_id
        .clone()
        .or_else(|| parsed.current_tier_id.clone());
    let mut base_status = "eligible".to_string();
    let mut base_reason_msg: Option<String> = None;

    if resolved_tier_id.is_none() {
        if !parsed.allowed_tier_ids.is_empty() {
            // 新账号具备反重力登录权限，允许在客户端首次登录激活（或自动调用 onboardUser 激活）
            let target_tier = parsed
                .default_allowed_tier_id
                .clone()
                .unwrap_or_else(|| parsed.allowed_tier_ids[0].clone());

            if auto_onboard {
                if let Some(onboard_pid) = try_onboard_default_tier(
                    &client,
                    &active_token.access_token,
                    &target_tier,
                    &ONBOARD_USER_ENDPOINTS,
                )
                .await
                {
                    if !onboard_pid.is_empty() {
                        resolved_project_id = Some(onboard_pid);
                    }
                    resolved_tier_id = Some(target_tier);
                    base_status = "eligible".to_string();
                    base_reason_msg = Some("已完成首次反重力准入激活".to_string());
                } else {
                    resolved_tier_id = Some(target_tier);
                    base_status = "needs_onboarding".to_string();
                    base_reason_msg =
                        Some("具备反重力登录资格（首次登录客户端确认条款即可激活）".to_string());
                }
            } else {
                resolved_tier_id = Some(target_tier);
                base_status = "needs_onboarding".to_string();
                base_reason_msg =
                    Some("具备反重力登录资格（首次登录客户端确认条款即可激活）".to_string());
            }
        } else {
            // paidTier == null && currentTier == null && allowedTiers == [] => 无反重力登录资格！
            let denied = classify_ineligible_tiers(&parsed.ineligible_tiers, now);
            return SingleAccountProbeOutput {
                account_id: acc.id,
                email: acc.email,
                access: denied,
                refreshed_token: if token_changed {
                    Some(active_token)
                } else {
                    None
                },
                ban_action: None,
            };
        }
    }

    if let Some(ref pid) = resolved_project_id {
        if active_token.project_id.as_deref() != Some(pid.as_str()) {
            active_token.project_id = Some(pid.clone());
        }
    }
    let should_save_token =
        token_changed || active_token.project_id != acc.token.project_id;

    // 第 3 层：配额摘要控制面 `retrieveUserQuotaSummary` 403 资格与验证锁检查
    if let Some(forbidden_body) = check_quota_summary_403(
        &client,
        &active_token.access_token,
        resolved_project_id.as_deref(),
        &QUOTA_SUMMARY_ENDPOINTS,
    )
    .await
    {
        let denied = classify_403_access_denial(
            &forbidden_body,
            resolved_tier_id,
            resolved_project_id,
            now,
        );
        // 若仅是地域 IP 不支持（如代理出口在受限区），同样明确呈现 region_restricted
        let ban_act = if denied.status == "tos_banned" {
            AccountBanInfo::classify_upstream(403, &forbidden_body)
                .map(AccessLockSyncAction::MarkBanned)
        } else if denied.status == "validation_required" {
            Some(AccessLockSyncAction::MarkValidationBlocked(forbidden_body))
        } else {
            None
        };
        return SingleAccountProbeOutput {
            account_id: acc.id,
            email: acc.email,
            access: denied,
            refreshed_token: if should_save_token {
                Some(active_token)
            } else {
                None
            },
            ban_action: ban_act,
        };
    }

    // 第 4 层：数据面 `v1internal:generateContent` 真实推理探针（对齐 v5.0.6-beta.6 权威探针状态机）
    let mut data_plane_verified = false;
    let mut ban_action: Option<AccessLockSyncAction> = None;

    if deep_probe {
        match quota::probe_account_ban(
            &active_token.access_token,
            resolved_project_id.as_deref(),
            Some(&acc.id),
            Some(&acc.email),
        )
        .await
        {
            quota::BanProbeOutcome::Banned(ban_info) => {
                return SingleAccountProbeOutput {
                    account_id: acc.id,
                    email: acc.email,
                    access: AntigravityAccessInfo {
                        eligible: false,
                        status: "tos_banned".to_string(),
                        reason_code: Some(ban_info.code.clone()),
                        reason_message: Some(ban_info.message.clone()),
                        tier_id: resolved_tier_id,
                        project_id: resolved_project_id,
                        validation_url: None,
                        appeal_url: ban_info.appeal_url.clone(),
                        data_plane_verified: true,
                        checked_at: now,
                    },
                    refreshed_token: if should_save_token {
                        Some(active_token)
                    } else {
                        None
                    },
                    ban_action: Some(AccessLockSyncAction::MarkBanned(ban_info)),
                };
            }
            quota::BanProbeOutcome::ValidationRequired(raw_body) => {
                let extracted_url = extract_first_https_url(&raw_body);
                let concise_msg = serde_json::from_str::<serde_json::Value>(&raw_body)
                    .ok()
                    .and_then(|v| {
                        v.pointer("/error/message")
                            .and_then(|m| m.as_str())
                            .or_else(|| v.get("message").and_then(|m| m.as_str()))
                            .map(str::to_string)
                    })
                    .unwrap_or_else(|| raw_body.trim().chars().take(260).collect());
                return SingleAccountProbeOutput {
                    account_id: acc.id,
                    email: acc.email,
                    access: AntigravityAccessInfo {
                        eligible: false,
                        status: "validation_required".to_string(),
                        reason_code: Some("VALIDATION_REQUIRED".to_string()),
                        reason_message: Some(if concise_msg.is_empty() {
                            "数据面推理探针触发风控验证挑战，需完成验证后才可使用反重力".to_string()
                        } else {
                            concise_msg
                        }),
                        tier_id: resolved_tier_id,
                        project_id: resolved_project_id,
                        validation_url: extracted_url,
                        appeal_url: None,
                        data_plane_verified: true,
                        checked_at: now,
                    },
                    refreshed_token: if should_save_token {
                        Some(active_token)
                    } else {
                        None
                    },
                    ban_action: Some(AccessLockSyncAction::MarkValidationBlocked(raw_body)),
                };
            }
            quota::BanProbeOutcome::Healthy => {
                data_plane_verified = true;
                if acc.banned {
                    ban_action = Some(AccessLockSyncAction::ClearBan);
                }
            }
            quota::BanProbeOutcome::Unknown => {
                // 若账号原本已被确认为封禁且本次探针因网络/无 project 返回 Unknown，保守维持封禁判定
                if acc.banned {
                    return SingleAccountProbeOutput {
                        account_id: acc.id,
                        email: acc.email,
                        access: AntigravityAccessInfo {
                            eligible: false,
                            status: "tos_banned".to_string(),
                            reason_code: acc
                                .banned_code
                                .clone()
                                .or_else(|| Some("TOS_VIOLATION".to_string())),
                            reason_message: acc.banned_reason.clone().or_else(|| {
                                Some("账号处于已确认的上游封禁状态".to_string())
                            }),
                            tier_id: resolved_tier_id,
                            project_id: resolved_project_id,
                            validation_url: None,
                            appeal_url: acc.ban_appeal_url.clone(),
                            data_plane_verified: false,
                            checked_at: now,
                        },
                        refreshed_token: if should_save_token {
                            Some(active_token)
                        } else {
                            None
                        },
                        ban_action: None,
                    };
                }
                // 对齐 v5.0.6-beta.6：若账号处于未解除的验证锁且本次探针未知，同样不得误判恢复
                if acc.validation_blocked {
                    return SingleAccountProbeOutput {
                        account_id: acc.id,
                        email: acc.email,
                        access: AntigravityAccessInfo {
                            eligible: false,
                            status: "validation_required".to_string(),
                            reason_code: Some("VALIDATION_REQUIRED".to_string()),
                            reason_message: acc.validation_blocked_reason.clone().or_else(|| {
                                Some("账号处于未解除的 Google 验证锁定状态".to_string())
                            }),
                            tier_id: resolved_tier_id,
                            project_id: resolved_project_id,
                            validation_url: acc.validation_url.clone(),
                            appeal_url: None,
                            data_plane_verified: false,
                            checked_at: now,
                        },
                        refreshed_token: if should_save_token {
                            Some(active_token)
                        } else {
                            None
                        },
                        ban_action: None,
                    };
                }
            }
        }
    }

    SingleAccountProbeOutput {
        account_id: acc.id,
        email: acc.email,
        access: AntigravityAccessInfo {
            eligible: true,
            status: base_status,
            reason_code: None,
            reason_message: base_reason_msg,
            tier_id: resolved_tier_id,
            project_id: resolved_project_id,
            validation_url: None,
            appeal_url: None,
            data_plane_verified,
            checked_at: now,
        },
        refreshed_token: if should_save_token {
            Some(active_token)
        } else {
            None
        },
        ban_action,
    }
}

fn persist_access_probe_outputs(outputs: &[SingleAccountProbeOutput]) -> Result<(), String> {
    if outputs.is_empty() {
        return Ok(());
    }

    // 先在主文件锁下批量写入 antigravity_access 与刷新后的 token / validation_url / probe_state
    {
        let _guard = account::lock_account_file_updates()?;
        for out in outputs {
            if let Ok(mut acc) = account::load_account(&out.account_id) {
                acc.antigravity_access = Some(out.access.clone());
                if let Some(ref tok) = out.refreshed_token {
                    acc.token = tok.clone();
                }
                if let Some(ref val_url) = out.access.validation_url {
                    acc.validation_url = Some(val_url.clone());
                }
                if out.access.data_plane_verified {
                    acc.last_ban_probed_at = Some(out.access.checked_at);
                    acc.probe_state = Some(match out.access.status.as_str() {
                        "tos_banned" => AccountProbeState::Banned,
                        "validation_required" => AccountProbeState::ValidationRequired,
                        _ => AccountProbeState::Healthy,
                    });
                }
                account::save_account(&acc)?;
            }
        }
    }

    // 同步封禁、解封或验证阻断标记（其内部会获取 ACCOUNT_INDEX_LOCK 并通知网关重载）
    for out in outputs {
        match &out.ban_action {
            Some(AccessLockSyncAction::MarkBanned(ban_info)) => {
                let _ = account::mark_account_banned(&out.account_id, ban_info);
            }
            Some(AccessLockSyncAction::ClearBan) => {
                let _ = account::clear_account_ban(&out.account_id);
            }
            Some(AccessLockSyncAction::MarkValidationBlocked(raw_reason)) => {
                let _ = account::mark_account_validation_blocked(
                    &out.account_id,
                    out.access.checked_at + 600,
                    raw_reason,
                );
            }
            None => {}
        }
    }

    Ok(())
}

fn emit_access_progress(
    app_handle: Option<&tauri::AppHandle>,
    event: &AntigravityAccessProgressEvent,
) {
    if let Some(app) = app_handle {
        use tauri::Emitter;
        let _ = app.emit("accounts://access-check-progress", event);
    }
}

fn emit_accounts_changed(app_handle: Option<&tauri::AppHandle>) {
    crate::modules::log_bridge::emit_accounts_refreshed();
    if let Some(app) = app_handle {
        use tauri::Emitter;
        let _ = app.emit("accounts://refreshed", ());
    }
}

/// 【检测反重力权限】：批量或单账号检测 Google 账号是否拥有登录并使用反重力的完整权限
pub async fn check_antigravity_access_logic(
    app_handle: Option<&tauri::AppHandle>,
    req: CheckAntigravityAccessRequest,
) -> Result<AntigravityAccessCheckResult, String> {
    let deep_probe = req.deep_probe.unwrap_or(true);
    let auto_onboard = req.auto_onboard.unwrap_or(false);

    let all_accounts = tokio::task::spawn_blocking(account::list_accounts)
        .await
        .map_err(|e| format!("读取本地账号列表失败: {}", e))??;

    let targets: Vec<Account> = match req.account_ids.as_deref() {
        Some(ids) if !ids.is_empty() => {
            let wanted: HashSet<&str> = ids.iter().map(String::as_str).collect();
            all_accounts
                .into_iter()
                .filter(|a| wanted.contains(a.id.as_str()))
                .collect()
        }
        _ => all_accounts,
    };

    let total = targets.len();
    if total == 0 {
        return Ok(AntigravityAccessCheckResult {
            total_checked: 0,
            eligible_count: 0,
            ineligible_count: 0,
            tos_banned_count: 0,
            validation_required_count: 0,
            restricted_count: 0,
            token_invalid_count: 0,
            unknown_count: 0,
            items: Vec::new(),
        });
    }

    let concurrency = config::load_app_config()
        .map(|c| c.refresh_concurrency.clamp(1, 10) as usize)
        .unwrap_or(5);

    emit_access_progress(
        app_handle,
        &AntigravityAccessProgressEvent {
            current: 0,
            total,
            eligible_count: 0,
            ineligible_count: 0,
            unknown_count: 0,
            current_email: targets.first().map(|a| a.email.clone()),
        },
    );

    let completed = Arc::new(AtomicUsize::new(0));
    let eligible_live = Arc::new(AtomicUsize::new(0));
    let ineligible_live = Arc::new(AtomicUsize::new(0));
    let unknown_live = Arc::new(AtomicUsize::new(0));

    let order_map: HashMap<String, usize> = targets
        .iter()
        .enumerate()
        .map(|(idx, a)| (a.id.clone(), idx))
        .collect();

    let mut outputs: Vec<SingleAccountProbeOutput> = stream::iter(targets.into_iter().map(|acc| {
        let completed = completed.clone();
        let eligible_live = eligible_live.clone();
        let ineligible_live = ineligible_live.clone();
        let unknown_live = unknown_live.clone();
        async move {
            let out = probe_single_account_access(acc, deep_probe, auto_onboard).await;
            let done = completed.fetch_add(1, Ordering::SeqCst) + 1;
            if out.access.eligible {
                eligible_live.fetch_add(1, Ordering::SeqCst);
            } else if out.access.status == "unknown" {
                unknown_live.fetch_add(1, Ordering::SeqCst);
            } else {
                ineligible_live.fetch_add(1, Ordering::SeqCst);
            }
            emit_access_progress(
                app_handle,
                &AntigravityAccessProgressEvent {
                    current: done,
                    total,
                    eligible_count: eligible_live.load(Ordering::SeqCst),
                    ineligible_count: ineligible_live.load(Ordering::SeqCst),
                    unknown_count: unknown_live.load(Ordering::SeqCst),
                    current_email: Some(out.email.clone()),
                },
            );
            out
        }
    }))
    .buffer_unordered(concurrency)
    .collect()
    .await;

    outputs.sort_by_key(|o| order_map.get(&o.account_id).copied().unwrap_or(usize::MAX));

    let outputs_for_save = outputs
        .iter()
        .map(|o| SingleAccountProbeOutput {
            account_id: o.account_id.clone(),
            email: o.email.clone(),
            access: o.access.clone(),
            refreshed_token: o.refreshed_token.clone(),
            ban_action: o.ban_action.clone(),
        })
        .collect::<Vec<_>>();

    tokio::task::spawn_blocking(move || persist_access_probe_outputs(&outputs_for_save))
        .await
        .map_err(|e| format!("保存反重力权限检测结果失败: {}", e))??;

    emit_accounts_changed(app_handle);

    let mut eligible_count = 0usize;
    let mut ineligible_count = 0usize;
    let mut tos_banned_count = 0usize;
    let mut validation_required_count = 0usize;
    let mut restricted_count = 0usize;
    let mut token_invalid_count = 0usize;
    let mut unknown_count = 0usize;
    let mut items = Vec::with_capacity(outputs.len());

    for out in outputs {
        if out.access.eligible {
            eligible_count += 1;
        } else {
            match out.access.status.as_str() {
                "unknown" => unknown_count += 1,
                "tos_banned" => {
                    ineligible_count += 1;
                    tos_banned_count += 1;
                }
                "validation_required" => {
                    ineligible_count += 1;
                    validation_required_count += 1;
                }
                "token_invalid" => {
                    ineligible_count += 1;
                    token_invalid_count += 1;
                }
                _ => {
                    ineligible_count += 1;
                    restricted_count += 1;
                }
            }
        }

        items.push(AntigravityAccessItemResult {
            account_id: out.account_id,
            email: out.email,
            access: out.access,
        });
    }

    logger::log_info(&format!(
        "[AntigravityAccess] 权限检测完成: 共检测 {} 个账号，有登录权限 {} 个，无权限 {} 个（封禁 {} / 需验证 {} / 资格或区域受限 {} / 凭证失效 {}），网络未知 {} 个",
        total,
        eligible_count,
        ineligible_count,
        tos_banned_count,
        validation_required_count,
        restricted_count,
        token_invalid_count,
        unknown_count
    ));

    Ok(AntigravityAccessCheckResult {
        total_checked: total,
        eligible_count,
        ineligible_count,
        tos_banned_count,
        validation_required_count,
        restricted_count,
        token_invalid_count,
        unknown_count,
        items,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_load_code_assist_and_ineligible_classifications() {
        // 1. 年龄受限无资格
        let age_json = serde_json::json!({
            "ineligibleTiers": [
                {
                    "reasonCode": "INELIGIBLE_AGE",
                    "reasonMessage": "User does not meet minimum age requirement (18+) for Antigravity",
                    "tierId": "free-tier"
                }
            ]
        });
        let parsed_age = parse_load_code_assist_json(&age_json);
        assert!(parsed_age.current_tier_id.is_none());
        assert!(parsed_age.allowed_tier_ids.is_empty());
        let info_age = classify_ineligible_tiers(&parsed_age.ineligible_tiers, 1700000000);
        assert!(!info_age.eligible);
        assert_eq!(info_age.status, "age_restricted");
        assert_eq!(info_age.reason_code.as_deref(), Some("INELIGIBLE_AGE"));

        // 2. 地区锁区受限
        let region_json = serde_json::json!({
            "ineligibleTiers": [
                {
                    "reasonCode": "UNSUPPORTED_USER_LOCATION",
                    "reasonMessage": "Antigravity is not available in your country or region."
                }
            ]
        });
        let parsed_region = parse_load_code_assist_json(&region_json);
        let info_region = classify_ineligible_tiers(&parsed_region.ineligible_tiers, 1700000000);
        assert!(!info_region.eligible);
        assert_eq!(info_region.status, "region_restricted");

        // 3. Google Workspace 企业管理员禁用
        let ws_json = serde_json::json!({
            "ineligibleTiers": [
                {
                    "reasonCode": "DASHER_USER_DISABLED_BY_ADMIN",
                    "reasonMessage": "Your Google Workspace administrator has disabled access."
                }
            ]
        });
        let parsed_ws = parse_load_code_assist_json(&ws_json);
        let info_ws = classify_ineligible_tiers(&parsed_ws.ineligible_tiers, 1700000000);
        assert!(!info_ws.eligible);
        assert_eq!(info_ws.status, "workspace_restricted");

        // 4. 新号可正常 Onboarding 激活
        let onboard_json = serde_json::json!({
            "allowedTiers": [
                { "id": "free-tier", "name": "Antigravity Starter", "isDefault": true }
            ]
        });
        let parsed_onboard = parse_load_code_assist_json(&onboard_json);
        assert_eq!(
            parsed_onboard.default_allowed_tier_id.as_deref(),
            Some("free-tier")
        );
    }

    #[test]
    fn test_classify_403_access_denial_variants() {
        let val_body = r#"{"error":{"code":403,"message":"VALIDATION_REQUIRED: Please verify your account at https://accounts.google.com/signin/continue?sarp=1"}}"#;
        let val_info = classify_403_access_denial(val_body, None, None, 1700000000);
        assert!(!val_info.eligible);
        assert_eq!(val_info.status, "validation_required");
        assert_eq!(
            val_info.validation_url.as_deref(),
            Some("https://accounts.google.com/signin/continue?sarp=1")
        );

        let tos_body = r#"{"error":{"code":403,"status":"PERMISSION_DENIED","message":"TOS_VIOLATION: Account suspended for violation of terms of service"}}"#;
        let tos_info = classify_403_access_denial(tos_body, Some("g1-pro-tier".into()), None, 1700000000);
        assert!(!tos_info.eligible);
        assert_eq!(tos_info.status, "tos_banned");

        let inelig_body = r#"{"error":{"code":403,"message":"Account is not eligible for Antigravity"}}"#;
        let inelig_info = classify_403_access_denial(inelig_body, None, None, 1700000000);
        assert!(!inelig_info.eligible);
        assert_eq!(inelig_info.status, "ineligible");
    }
}
