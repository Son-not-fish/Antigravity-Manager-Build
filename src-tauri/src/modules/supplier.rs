use crate::models::{
    Account, SupplierAccountInfo, SupplierConfig, DEFAULT_SUPPLIER_BASE_URL,
};
use crate::modules::{account, config, logger};
use futures::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

const SUPPLIER_UPLOAD_CHUNK_SIZE: usize = 20;
const SUPPLIER_LIST_PAGE_SIZE: usize = 200;
const SUPPLIER_MAX_PAGES: usize = 50;
const SUPPLIER_USAGE_CONCURRENCY: usize = 6;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SupplierConfigPatch {
    #[serde(default, alias = "baseUrl")]
    pub base_url: Option<String>,
    #[serde(default, alias = "apiKey")]
    pub api_key: Option<String>,
    #[serde(default, alias = "onConflict")]
    pub on_conflict: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BatchUploadSupplierRequest {
    #[serde(default, alias = "accountIds")]
    pub account_ids: Option<Vec<String>>,
    /// 默认 true：只上传未上台子的账号
    #[serde(default, alias = "onlyUnuploaded")]
    pub only_unuploaded: Option<bool>,
    /// 是否跳过本地已禁用/封禁/403 锁定的异常账号（默认 false）
    #[serde(default, alias = "skipAbnormal")]
    pub skip_abnormal: Option<bool>,
    /// 是否跳过已检测确认“无反重力登录权限”的账号（默认 true）
    #[serde(default, alias = "skipIneligible")]
    pub skip_ineligible: Option<bool>,
    /// 上号前是否先自动对待上传候选账号执行一次反重力登录权限检测（默认 false）
    #[serde(default, alias = "checkAccessBeforeUpload")]
    pub check_access_before_upload: Option<bool>,
    /// 上传前是否先同步一次台子在线列表，确保准确识别“未上台子”账号（默认跟随 only_unuploaded）
    #[serde(default, alias = "syncBeforeUpload")]
    pub sync_before_upload: Option<bool>,
    #[serde(default, alias = "onConflict")]
    pub on_conflict: Option<String>,
    #[serde(default, alias = "baseUrl")]
    pub base_url: Option<String>,
    #[serde(default, alias = "apiKey")]
    pub api_key: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CheckSupplierRequest {
    #[serde(default, alias = "accountIds")]
    pub account_ids: Option<Vec<String>>,
    /// 是否对匹配到的台子账号额外拉取单账号 `/usage?range=24h` 接口数据
    #[serde(default, alias = "verifyUsage")]
    pub verify_usage: Option<bool>,
    #[serde(default, alias = "baseUrl")]
    pub base_url: Option<String>,
    #[serde(default, alias = "apiKey")]
    pub api_key: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct QuerySupplierUsageRequest {
    #[serde(alias = "accountId")]
    pub account_id: String,
    #[serde(default)]
    pub range: Option<String>,
    #[serde(default, alias = "baseUrl")]
    pub base_url: Option<String>,
    #[serde(default, alias = "apiKey")]
    pub api_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SupplierProgressEvent {
    pub phase: String,
    pub current: usize,
    pub total: usize,
    pub created: usize,
    pub updated: usize,
    pub skipped: usize,
    pub failed: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_email: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SupplierUploadItemResult {
    pub local_account_id: String,
    pub email: String,
    /// "created" | "updated" | "skipped" | "failed" | "already_uploaded"
    pub result: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supplier_account_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tier_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SupplierUploadResult {
    pub total_candidates: usize,
    pub already_uploaded_skipped: usize,
    pub total_uploaded_attempt: usize,
    pub created: usize,
    pub updated: usize,
    pub skipped: usize,
    pub failed: usize,
    pub items: Vec<SupplierUploadItemResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SupplierCheckItemResult {
    pub local_account_id: String,
    pub email: String,
    pub uploaded: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supplier_account_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tier_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schedulable: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requests_24h: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub errors_24h: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rate_limited_24h: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matched_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SupplierCheckResult {
    pub total_checked: usize,
    pub uploaded_count: usize,
    pub unuploaded_count: usize,
    pub active_count: usize,
    pub abnormal_count: usize,
    pub remote_total: usize,
    pub items: Vec<SupplierCheckItemResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SupplierSingleUsageResult {
    pub local_account_id: String,
    pub supplier_account_id: String,
    pub email: String,
    pub range: String,
    pub uploaded: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requests_24h: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub errors_24h: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rate_limited_24h: Option<u64>,
    pub raw: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SupplierConnectionTestResult {
    pub ok: bool,
    pub base_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_total: Option<usize>,
    pub message: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
struct RemoteSupplierUsage {
    #[serde(default)]
    requests_24h: Option<u64>,
    #[serde(default)]
    errors_24h: Option<u64>,
    #[serde(default)]
    rate_limited_24h: Option<u64>,
    #[serde(default)]
    last_used_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct RemoteSupplierAccount {
    #[serde(default, alias = "account_id")]
    id: String,
    #[serde(default)]
    email: String,
    #[serde(default)]
    project_id: Option<String>,
    #[serde(default)]
    tier_id: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    schedulable: Option<bool>,
    #[serde(default)]
    disabled: Option<bool>,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    usage: Option<RemoteSupplierUsage>,
}

#[derive(Debug, Clone, Deserialize, Default)]
struct RemoteImportItem {
    #[serde(default, rename = "ref")]
    reference: Option<String>,
    #[serde(default)]
    result: String,
    #[serde(default, alias = "id")]
    account_id: Option<String>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    tier_id: Option<String>,
    #[serde(default)]
    project_id: Option<String>,
    #[serde(default)]
    warnings: Vec<String>,
    #[serde(default, alias = "message", alias = "reason")]
    error: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
struct RemoteImportResponse {
    #[serde(default)]
    items: Vec<RemoteImportItem>,
}

fn clean_bearer_prefix(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("bearer ") {
        trimmed[7..].trim().to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn normalize_base_url(raw: Option<&str>, fallback: &str) -> Result<String, String> {
    let candidate = raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            let fb = fallback.trim();
            if fb.is_empty() {
                DEFAULT_SUPPLIER_BASE_URL
            } else {
                fb
            }
        });
    let cleaned = candidate.trim_end_matches('/').to_string();
    let parsed = url::Url::parse(&cleaned)
        .map_err(|e| format!("无效的台子接口地址 '{}': {}", cleaned, e))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(format!(
            "台子接口地址仅支持 http 或 https 协议: {}",
            cleaned
        ));
    }
    Ok(cleaned)
}

pub fn normalize_on_conflict(raw: Option<&str>, fallback: &str) -> String {
    let candidate = raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback)
        .to_ascii_lowercase();
    match candidate.as_str() {
        "skip" => "skip".to_string(),
        _ => "update".to_string(),
    }
}

/// 读取当前生效的台子接口配置（支持环境变量兜底）
pub fn get_effective_supplier_config() -> Result<SupplierConfig, String> {
    let app_cfg = config::load_app_config()?;
    let mut supplier = app_cfg.supplier;

    if supplier.base_url.trim().is_empty()
        || (supplier.api_key.trim().is_empty()
            && supplier
                .base_url
                .trim()
                .trim_end_matches('/')
                .eq_ignore_ascii_case("https://g01web.agentdata.vip/api/supplier"))
    {
        supplier.base_url = DEFAULT_SUPPLIER_BASE_URL.to_string();
    }
    if let Ok(env_url) =
        std::env::var("ABV_SUPPLIER_BASE_URL").or_else(|_| std::env::var("ABV_SUPPLIER_URL"))
    {
        if !env_url.trim().is_empty() && supplier.base_url == DEFAULT_SUPPLIER_BASE_URL {
            if let Ok(norm) = normalize_base_url(Some(&env_url), DEFAULT_SUPPLIER_BASE_URL) {
                supplier.base_url = norm;
            }
        }
    }

    if supplier.api_key.trim().is_empty() {
        if let Ok(env_key) =
            std::env::var("ABV_SUPPLIER_API_KEY").or_else(|_| std::env::var("ABV_SUPPLIER_TOKEN"))
        {
            let cleaned = clean_bearer_prefix(&env_key);
            if !cleaned.is_empty() {
                supplier.api_key = cleaned;
            }
        }
    } else {
        supplier.api_key = clean_bearer_prefix(&supplier.api_key);
    }

    supplier.on_conflict = normalize_on_conflict(Some(&supplier.on_conflict), "update");
    Ok(supplier)
}

/// 持久化更新台子接口配置
pub async fn save_supplier_config(patch: SupplierConfigPatch) -> Result<SupplierConfig, String> {
    let _publication = config::lock_config_publication().await?;
    let current = get_effective_supplier_config().unwrap_or_default();

    let next_base_url = normalize_base_url(patch.base_url.as_deref(), &current.base_url)?;
    let next_api_key = match patch.api_key {
        Some(raw) => clean_bearer_prefix(&raw),
        None => current.api_key,
    };
    let next_on_conflict =
        normalize_on_conflict(patch.on_conflict.as_deref(), &current.on_conflict);

    let updated = config::update_app_config(|cfg| {
        cfg.supplier = SupplierConfig {
            base_url: next_base_url.clone(),
            api_key: next_api_key.clone(),
            on_conflict: next_on_conflict.clone(),
        };
    })?;

    Ok(updated.supplier)
}

/// 测试台子接口地址与令牌连通性
pub async fn test_supplier_connection_logic(
    patch: SupplierConfigPatch,
) -> Result<SupplierConnectionTestResult, String> {
    let (base_url, api_key, _) = resolve_runtime_credentials(
        patch.base_url.as_deref(),
        patch.api_key.as_deref(),
        patch.on_conflict.as_deref(),
    )?;
    let client = build_supplier_http_client(&base_url, 15)?;
    let test_url = format!("{}/accounts?page=1&page_size=5&limit=5", base_url);

    let resp = apply_supplier_auth(client.get(&test_url), &api_key)
        .send()
        .await
        .map_err(|e| format!("连接台子接口失败 ({}): {}", base_url, e))?;

    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| format!("读取台子响应失败: {}", e))?;

    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(format!(
            "台子令牌鉴权失败 ({})，请检查 Token 是否正确",
            extract_error_message(status, &text)
        ));
    }
    if !status.is_success() {
        return Err(format!(
            "台子接口返回错误 ({})",
            extract_error_message(status, &text)
        ));
    }

    let remote_total = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| parse_remote_accounts_page(&v).ok())
        .and_then(|(items, total)| total.or(Some(items.len())));

    let message = match remote_total {
        Some(n) => format!("连接与鉴权成功！当前台子在线账号共 {} 个", n),
        None => "连接与鉴权成功！".to_string(),
    };

    Ok(SupplierConnectionTestResult {
        ok: true,
        base_url,
        remote_total,
        message,
    })
}

fn resolve_runtime_credentials(
    override_base_url: Option<&str>,
    override_api_key: Option<&str>,
    override_on_conflict: Option<&str>,
) -> Result<(String, String, String), String> {
    let effective = get_effective_supplier_config()?;
    let base_url = normalize_base_url(override_base_url, &effective.base_url)?;
    let api_key = override_api_key
        .map(clean_bearer_prefix)
        .filter(|s| !s.is_empty())
        .unwrap_or(effective.api_key);
    if api_key.is_empty() {
        return Err("请先配置台子接口令牌（Authorization: Bearer yfp_...）".to_string());
    }
    let on_conflict = normalize_on_conflict(override_on_conflict, &effective.on_conflict);
    Ok((base_url, api_key, on_conflict))
}

fn is_loopback_target(base_url: &str) -> bool {
    url::Url::parse(base_url)
        .ok()
        .and_then(|u| {
            u.host_str().map(|h| {
                let clean = h.trim_matches(|c| c == '[' || c == ']');
                clean == "127.0.0.1" || clean == "::1" || clean.eq_ignore_ascii_case("localhost")
            })
        })
        .unwrap_or(false)
}

fn build_supplier_http_client(base_url: &str, timeout_secs: u64) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(timeout_secs));

    if is_loopback_target(base_url) {
        builder = builder.no_proxy();
    } else if let Ok(cfg) = config::load_app_config() {
        let up = cfg.proxy.upstream_proxy;
        if up.enabled && !up.url.trim().is_empty() {
            if let Ok(proxy) = reqwest::Proxy::all(up.url.trim()) {
                builder = builder.proxy(proxy);
            }
        }
    }

    builder
        .build()
        .map_err(|e| format!("创建台子 HTTP 客户端失败: {}", e))
}

fn apply_supplier_auth(
    req: reqwest::RequestBuilder,
    api_key: &str,
) -> reqwest::RequestBuilder {
    req.header(
        reqwest::header::AUTHORIZATION,
        format!("Bearer {}", api_key),
    )
    .header("X-Api-Key", api_key)
    .header(reqwest::header::ACCEPT, "application/json")
}

fn extract_error_message(status: reqwest::StatusCode, raw_body: &str) -> String {
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(raw_body) {
        if let Some(msg) = val
            .get("error")
            .and_then(|e| {
                e.as_str()
                    .or_else(|| e.get("message").and_then(|m| m.as_str()))
            })
            .or_else(|| val.get("message").and_then(|m| m.as_str()))
            .or_else(|| val.get("detail").and_then(|m| m.as_str()))
        {
            return format!("HTTP {}: {}", status.as_u16(), msg);
        }
    }
    let snippet: String = raw_body.trim().chars().take(240).collect();
    if snippet.is_empty() {
        format!("HTTP {}", status.as_u16())
    } else {
        format!("HTTP {}: {}", status.as_u16(), snippet)
    }
}

fn parse_remote_accounts_page(
    val: &serde_json::Value,
) -> Result<(Vec<RemoteSupplierAccount>, Option<usize>), String> {
    let expected_total = val
        .get("total")
        .and_then(|v| v.as_u64())
        .or_else(|| {
            val.get("facets")
                .and_then(|f| f.get("all"))
                .and_then(|v| v.as_u64())
        })
        .map(|n| n as usize);

    let arr_val = if let Some(arr) = val.as_array() {
        Some(arr)
    } else {
        val.get("items")
            .and_then(|v| v.as_array())
            .or_else(|| val.get("accounts").and_then(|v| v.as_array()))
            .or_else(|| val.get("data").and_then(|v| v.as_array()))
    };

    let Some(arr) = arr_val else {
        return Err("台子返回账号列表格式无法识别（缺少 items 数组）".to_string());
    };

    let mut parsed = Vec::with_capacity(arr.len());
    for entry in arr {
        if let Ok(item) = serde_json::from_value::<RemoteSupplierAccount>(entry.clone()) {
            parsed.push(item);
        }
    }
    Ok((parsed, expected_total))
}

#[derive(Debug)]
enum FetchRemoteAccountsOutcome {
    Listed(Vec<RemoteSupplierAccount>),
    EndpointUnsupported(String),
}

/// 分页拉取台子全部账号列表（当服务端单页返回全部时自动去重即停）
async fn fetch_all_remote_supplier_accounts(
    client: &reqwest::Client,
    base_url: &str,
    api_key: &str,
) -> Result<FetchRemoteAccountsOutcome, String> {
    let mut collected: Vec<RemoteSupplierAccount> = Vec::new();
    let mut seen_keys: HashSet<String> = HashSet::new();

    for page in 1..=SUPPLIER_MAX_PAGES {
        let offset = collected.len();
        let url = if page == 1 {
            format!(
                "{}/accounts?page=1&page_size={}&limit={}",
                base_url, SUPPLIER_LIST_PAGE_SIZE, SUPPLIER_LIST_PAGE_SIZE
            )
        } else {
            format!(
                "{}/accounts?page={}&page_size={}&limit={}&offset={}",
                base_url, page, SUPPLIER_LIST_PAGE_SIZE, SUPPLIER_LIST_PAGE_SIZE, offset
            )
        };

        let resp = apply_supplier_auth(client.get(&url), api_key)
            .send()
            .await
            .map_err(|e| format!("请求台子账号列表失败: {}", e))?;

        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| format!("读取台子响应失败: {}", e))?;

        if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
            return Err(format!(
                "台子鉴权失败（{}），请检查令牌是否正确",
                extract_error_message(status, &text)
            ));
        }

        if status == reqwest::StatusCode::NOT_FOUND
            || status == reqwest::StatusCode::METHOD_NOT_ALLOWED
        {
            if page == 1 {
                return Ok(FetchRemoteAccountsOutcome::EndpointUnsupported(
                    extract_error_message(status, &text),
                ));
            }
            break;
        }

        if !status.is_success() {
            return Err(format!(
                "查询台子账号列表失败（{}）",
                extract_error_message(status, &text)
            ));
        }

        let json_val: serde_json::Value = serde_json::from_str(&text)
            .map_err(|e| format!("解析台子账号列表 JSON 失败: {}", e))?;
        let (page_items, expected_total) = parse_remote_accounts_page(&json_val)?;
        if page_items.is_empty() {
            break;
        }

        let page_raw_len = page_items.len();
        let mut added_in_page = 0usize;
        for item in page_items {
            let dedup_key = if !item.id.trim().is_empty() {
                format!("id:{}", item.id.trim())
            } else {
                format!("email:{}", item.email.trim().to_ascii_lowercase())
            };
            if seen_keys.insert(dedup_key) {
                collected.push(item);
                added_in_page += 1;
            }
        }

        // 若服务端忽略分页参数重复返回同一批数据，立即终止循环
        if added_in_page == 0 {
            break;
        }

        if let Some(total) = expected_total {
            if collected.len() >= total {
                break;
            }
        } else if page_raw_len < SUPPLIER_LIST_PAGE_SIZE {
            break;
        }
    }

    Ok(FetchRemoteAccountsOutcome::Listed(collected))
}

#[derive(Debug, Clone)]
enum SingleUsageProbeOutcome {
    Found {
        requests_24h: Option<u64>,
        errors_24h: Option<u64>,
        rate_limited_24h: Option<u64>,
        last_used_at: Option<String>,
        status: Option<String>,
        raw: serde_json::Value,
    },
    NotFound,
}

fn extract_u64_field(val: &serde_json::Value, keys: &[&str]) -> Option<u64> {
    for key in keys {
        if let Some(n) = val.get(*key).and_then(|v| v.as_u64()) {
            return Some(n);
        }
        if let Some(n) = val
            .get("summary")
            .and_then(|s| s.get(*key))
            .and_then(|v| v.as_u64())
        {
            return Some(n);
        }
        if let Some(n) = val
            .get("usage")
            .and_then(|s| s.get(*key))
            .and_then(|v| v.as_u64())
        {
            return Some(n);
        }
        if let Some(n) = val
            .get("totals")
            .and_then(|s| s.get(*key))
            .and_then(|v| v.as_u64())
        {
            return Some(n);
        }
    }
    None
}

fn extract_str_field(val: &serde_json::Value, keys: &[&str]) -> Option<String> {
    for key in keys {
        for container in [
            Some(val),
            val.get("summary"),
            val.get("usage"),
            val.get("account"),
        ]
        .into_iter()
        .flatten()
        {
            if let Some(s) = container
                .get(*key)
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

async fn fetch_single_account_usage(
    client: &reqwest::Client,
    base_url: &str,
    api_key: &str,
    supplier_account_id: &str,
    range: &str,
) -> Result<SingleUsageProbeOutcome, String> {
    let encoded_id = supplier_account_id.trim();
    if encoded_id.is_empty() {
        return Err("台子账号 ID 不能为空".to_string());
    }
    let url = format!(
        "{}/accounts/{}/usage?range={}",
        base_url, encoded_id, range
    );
    let resp = apply_supplier_auth(client.get(&url), api_key)
        .send()
        .await
        .map_err(|e| format!("查询单账号上号用量失败: {}", e))?;

    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| format!("读取单账号用量响应失败: {}", e))?;

    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(SingleUsageProbeOutcome::NotFound);
    }
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(format!(
            "台子鉴权失败（{}）",
            extract_error_message(status, &text)
        ));
    }
    if !status.is_success() {
        return Err(format!(
            "查询单账号情况失败（{}）",
            extract_error_message(status, &text)
        ));
    }

    let raw: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|_| {
        serde_json::json!({ "raw_text": text })
    });

    let requests_24h = extract_u64_field(
        &raw,
        &["requests_24h", "requests", "total_requests", "request_count"],
    );
    let errors_24h =
        extract_u64_field(&raw, &["errors_24h", "errors", "total_errors", "error_count"]);
    let rate_limited_24h = extract_u64_field(
        &raw,
        &["rate_limited_24h", "rate_limited", "rate_limit_count"],
    );
    let last_used_at = extract_str_field(&raw, &["last_used_at", "lastUsedAt"]);
    let acc_status = extract_str_field(&raw, &["status"]);

    Ok(SingleUsageProbeOutcome::Found {
        requests_24h,
        errors_24h,
        rate_limited_24h,
        last_used_at,
        status: acc_status,
        raw,
    })
}

fn match_masked_refresh_token(local_rt: &str, masked_rt: &str) -> bool {
    let local = local_rt.trim();
    let masked = masked_rt.trim();
    if local.is_empty() || masked.is_empty() {
        return false;
    }
    if let Some((prefix, suffix)) = masked.split_once("****") {
        let p = prefix.trim();
        let s = suffix.trim();
        p.len() >= 5
            && s.len() >= 3
            && local.len() > p.len() + s.len()
            && local.starts_with(p)
            && local.ends_with(s)
    } else {
        local == masked
    }
}

fn match_local_to_remote<'a>(
    local: &Account,
    remotes: &'a [RemoteSupplierAccount],
    by_id: &HashMap<String, usize>,
    by_email: &HashMap<String, usize>,
) -> Option<(&'a RemoteSupplierAccount, &'static str)> {
    if let Some(saved_id) = local
        .supplier_info
        .as_ref()
        .and_then(|s| s.supplier_account_id.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Some(&idx) = by_id.get(saved_id) {
            return Some((&remotes[idx], "account_id"));
        }
    }

    let email_key = local.email.trim().to_ascii_lowercase();
    if !email_key.is_empty() {
        if let Some(&idx) = by_email.get(&email_key) {
            return Some((&remotes[idx], "email"));
        }
    }

    let local_rt = local.token.refresh_token.trim();
    if !local_rt.is_empty() {
        let mut matched_indices = remotes.iter().enumerate().filter_map(|(idx, r)| {
            r.refresh_token
                .as_deref()
                .filter(|m| match_masked_refresh_token(local_rt, m))
                .map(|_| idx)
        });
        if let Some(first_idx) = matched_indices.next() {
            if matched_indices.next().is_none() {
                return Some((&remotes[first_idx], "refresh_token_mask"));
            }
        }
    }

    None
}

fn emit_supplier_progress(
    app_handle: Option<&tauri::AppHandle>,
    event: &SupplierProgressEvent,
) {
    if let Some(app) = app_handle {
        use tauri::Emitter;
        let _ = app.emit("accounts://supplier-progress", event);
    }
}

fn emit_accounts_changed(app_handle: Option<&tauri::AppHandle>) {
    crate::modules::log_bridge::emit_accounts_refreshed();
    if let Some(app) = app_handle {
        use tauri::Emitter;
        let _ = app.emit("accounts://refreshed", ());
    }
}

/// 在同步锁保护下批量回写账号的 `supplier_info`（网络 I/O 已在锁外完成）
fn persist_supplier_info_updates(
    updates: &HashMap<String, SupplierAccountInfo>,
) -> Result<(), String> {
    if updates.is_empty() {
        return Ok(());
    }
    let _guard = account::lock_account_file_updates()?;
    for (account_id, info) in updates {
        if let Ok(mut acc) = account::load_account(account_id) {
            // 若原本已有 uploaded_at 且本次仍为 uploaded 但未重设 uploaded_at，保留原 uploaded_at
            let prev_uploaded_at = acc.supplier_info.as_ref().and_then(|s| s.uploaded_at);
            let mut merged = info.clone();
            if merged.uploaded && merged.uploaded_at.is_none() {
                merged.uploaded_at = prev_uploaded_at;
            }
            acc.supplier_info = Some(merged);
            account::save_account(&acc)?;
        }
    }
    Ok(())
}

fn filter_target_accounts(
    all_accounts: Vec<Account>,
    account_ids: Option<&[String]>,
) -> Vec<Account> {
    match account_ids {
        Some(ids) if !ids.is_empty() => {
            let wanted: HashSet<&str> = ids.iter().map(String::as_str).collect();
            all_accounts
                .into_iter()
                .filter(|a| wanted.contains(a.id.as_str()))
                .collect()
        }
        _ => all_accounts,
    }
}

fn is_remote_status_healthy(
    status: Option<&str>,
    disabled: Option<bool>,
    schedulable: Option<bool>,
) -> bool {
    if disabled == Some(true) || schedulable == Some(false) {
        return false;
    }
    match status.map(|s| s.trim().to_ascii_lowercase()) {
        Some(ref s) if s == "active" || s == "ok" || s == "healthy" || s == "ready" => true,
        None => true,
        _ => false,
    }
}

/// 【检测上号情况】：批量查询所有（或选中）本地账号是否已上到台子里，并落盘同步状态
pub async fn check_supplier_accounts_logic(
    app_handle: Option<&tauri::AppHandle>,
    req: CheckSupplierRequest,
) -> Result<SupplierCheckResult, String> {
    let (base_url, api_key, _) = resolve_runtime_credentials(
        req.base_url.as_deref(),
        req.api_key.as_deref(),
        None,
    )?;

    let all_accounts = tokio::task::spawn_blocking(account::list_accounts)
        .await
        .map_err(|e| format!("读取本地账号列表任务失败: {}", e))??;
    let targets = filter_target_accounts(all_accounts, req.account_ids.as_deref());

    if targets.is_empty() {
        return Ok(SupplierCheckResult {
            total_checked: 0,
            uploaded_count: 0,
            unuploaded_count: 0,
            active_count: 0,
            abnormal_count: 0,
            remote_total: 0,
            items: Vec::new(),
        });
    }

    let client = build_supplier_http_client(&base_url, 30)?;
    let now = chrono::Utc::now().timestamp();
    let verify_usage = req.verify_usage.unwrap_or(false);

    emit_supplier_progress(
        app_handle,
        &SupplierProgressEvent {
            phase: "checking".to_string(),
            current: 0,
            total: targets.len(),
            created: 0,
            updated: 0,
            skipped: 0,
            failed: 0,
            current_email: None,
        },
    );

    let list_outcome = fetch_all_remote_supplier_accounts(&client, &base_url, &api_key).await?;

    let mut updates: HashMap<String, SupplierAccountInfo> = HashMap::with_capacity(targets.len());
    let mut items: Vec<SupplierCheckItemResult> = Vec::with_capacity(targets.len());
    let mut remote_total = 0usize;

    match list_outcome {
        FetchRemoteAccountsOutcome::Listed(remotes) => {
            remote_total = remotes.len();
            let mut by_id: HashMap<String, usize> = HashMap::with_capacity(remotes.len());
            let mut by_email: HashMap<String, usize> = HashMap::with_capacity(remotes.len());
            for (idx, r) in remotes.iter().enumerate() {
                if !r.id.trim().is_empty() {
                    by_id.entry(r.id.trim().to_string()).or_insert(idx);
                }
                if !r.email.trim().is_empty() {
                    by_email
                        .entry(r.email.trim().to_ascii_lowercase())
                        .or_insert(idx);
                }
            }

            // 收集需要单账号 `/accounts/{id}/usage?range=24h` 探测或核验的项：
            // 1. 用户显式开启 verify_usage 的已匹配账号
            // 2. 本地曾记录过 supplier_account_id 但在本次列表里未命中的账号（通过单账号接口二次核验）
            let mut usage_probe_targets: Vec<(usize, String)> = Vec::new();

            for (idx, local) in targets.iter().enumerate() {
                if let Some((remote, matched_by)) =
                    match_local_to_remote(local, &remotes, &by_id, &by_email)
                {
                    let supplier_id = if remote.id.trim().is_empty() {
                        local
                            .supplier_info
                            .as_ref()
                            .and_then(|s| s.supplier_account_id.clone())
                    } else {
                        Some(remote.id.trim().to_string())
                    };
                    let req_24h = remote.usage.as_ref().and_then(|u| u.requests_24h);
                    let err_24h = remote.usage.as_ref().and_then(|u| u.errors_24h);
                    let rl_24h = remote.usage.as_ref().and_then(|u| u.rate_limited_24h);
                    let last_used_at = remote
                        .usage
                        .as_ref()
                        .and_then(|u| u.last_used_at.clone());

                    if verify_usage {
                        if let Some(ref sid) = supplier_id {
                            usage_probe_targets.push((idx, sid.clone()));
                        }
                    }

                    updates.insert(
                        local.id.clone(),
                        SupplierAccountInfo {
                            uploaded: true,
                            supplier_account_id: supplier_id.clone(),
                            status: remote.status.clone(),
                            tier_id: remote.tier_id.clone(),
                            project_id: remote.project_id.clone(),
                            schedulable: remote.schedulable,
                            disabled: remote.disabled,
                            requests_24h: req_24h,
                            errors_24h: err_24h,
                            rate_limited_24h: rl_24h,
                            uploaded_at: local
                                .supplier_info
                                .as_ref()
                                .and_then(|s| s.uploaded_at)
                                .or(Some(now)),
                            checked_at: Some(now),
                            last_error: None,
                        },
                    );

                    items.push(SupplierCheckItemResult {
                        local_account_id: local.id.clone(),
                        email: local.email.clone(),
                        uploaded: true,
                        supplier_account_id: supplier_id,
                        status: remote.status.clone(),
                        tier_id: remote.tier_id.clone(),
                        project_id: remote.project_id.clone(),
                        schedulable: remote.schedulable,
                        disabled: remote.disabled,
                        requests_24h: req_24h,
                        errors_24h: err_24h,
                        rate_limited_24h: rl_24h,
                        last_used_at,
                        matched_by: Some(matched_by.to_string()),
                        error: None,
                    });
                } else {
                    let prev_sid = local
                        .supplier_info
                        .as_ref()
                        .and_then(|s| s.supplier_account_id.clone())
                        .filter(|s| !s.trim().is_empty());

                    if let Some(ref sid) = prev_sid {
                        usage_probe_targets.push((idx, sid.clone()));
                    }

                    updates.insert(
                        local.id.clone(),
                        SupplierAccountInfo {
                            uploaded: false,
                            supplier_account_id: None,
                            status: None,
                            tier_id: None,
                            project_id: None,
                            schedulable: None,
                            disabled: None,
                            requests_24h: None,
                            errors_24h: None,
                            rate_limited_24h: None,
                            uploaded_at: None,
                            checked_at: Some(now),
                            last_error: None,
                        },
                    );

                    items.push(SupplierCheckItemResult {
                        local_account_id: local.id.clone(),
                        email: local.email.clone(),
                        uploaded: false,
                        supplier_account_id: None,
                        status: None,
                        tier_id: None,
                        project_id: None,
                        schedulable: None,
                        disabled: None,
                        requests_24h: None,
                        errors_24h: None,
                        rate_limited_24h: None,
                        last_used_at: None,
                        matched_by: None,
                        error: None,
                    });
                }
            }

            if !usage_probe_targets.is_empty() {
                let probe_results: Vec<(usize, String, Result<SingleUsageProbeOutcome, String>)> =
                    stream::iter(usage_probe_targets.into_iter().map(|(item_idx, sid)| {
                        let c = client.clone();
                        let b = base_url.clone();
                        let k = api_key.clone();
                        async move {
                            let res = fetch_single_account_usage(&c, &b, &k, &sid, "24h").await;
                            (item_idx, sid, res)
                        }
                    }))
                    .buffer_unordered(SUPPLIER_USAGE_CONCURRENCY)
                    .collect()
                    .await;

                for (item_idx, sid, probe_res) in probe_results {
                    let local_id = items[item_idx].local_account_id.clone();
                    match probe_res {
                        Ok(SingleUsageProbeOutcome::Found {
                            requests_24h,
                            errors_24h,
                            rate_limited_24h,
                            last_used_at,
                            status,
                            ..
                        }) => {
                            let item = &mut items[item_idx];
                            item.uploaded = true;
                            if item.supplier_account_id.is_none() {
                                item.supplier_account_id = Some(sid.clone());
                            }
                            if item.matched_by.is_none() {
                                item.matched_by = Some("usage_probe".to_string());
                            }
                            if requests_24h.is_some() {
                                item.requests_24h = requests_24h;
                            }
                            if errors_24h.is_some() {
                                item.errors_24h = errors_24h;
                            }
                            if rate_limited_24h.is_some() {
                                item.rate_limited_24h = rate_limited_24h;
                            }
                            if last_used_at.is_some() {
                                item.last_used_at = last_used_at;
                            }
                            if item.status.is_none() {
                                item.status = status.clone();
                            }

                            if let Some(info) = updates.get_mut(&local_id) {
                                info.uploaded = true;
                                if info.supplier_account_id.is_none() {
                                    info.supplier_account_id = Some(sid);
                                }
                                if requests_24h.is_some() {
                                    info.requests_24h = requests_24h;
                                }
                                if errors_24h.is_some() {
                                    info.errors_24h = errors_24h;
                                }
                                if rate_limited_24h.is_some() {
                                    info.rate_limited_24h = rate_limited_24h;
                                }
                                if info.status.is_none() {
                                    info.status = status;
                                }
                                if info.uploaded_at.is_none() {
                                    info.uploaded_at = Some(now);
                                }
                            }
                        }
                        Ok(SingleUsageProbeOutcome::NotFound) => {
                            if items[item_idx].matched_by.is_none() {
                                items[item_idx].uploaded = false;
                            }
                        }
                        Err(err) => {
                            if items[item_idx].matched_by.is_none() {
                                items[item_idx].error = Some(err);
                            }
                        }
                    }
                }
            }
        }
        FetchRemoteAccountsOutcome::EndpointUnsupported(_reason) => {
            // 列表接口不可用时，回退使用文档中的单账号查询接口 `/accounts/ACCOUNT_ID/usage?range=24h` 并发检测
            let probe_results: Vec<(Account, Option<String>, Option<Result<SingleUsageProbeOutcome, String>>)> =
                stream::iter(targets.into_iter().map(|local| {
                    let c = client.clone();
                    let b = base_url.clone();
                    let k = api_key.clone();
                    async move {
                        let sid = local
                            .supplier_info
                            .as_ref()
                            .and_then(|s| s.supplier_account_id.clone())
                            .filter(|s| !s.trim().is_empty());
                        let res = match sid {
                            Some(ref id) => {
                                Some(fetch_single_account_usage(&c, &b, &k, id, "24h").await)
                            }
                            None => None,
                        };
                        (local, sid, res)
                    }
                }))
                .buffer_unordered(SUPPLIER_USAGE_CONCURRENCY)
                .collect()
                .await;

            for (local, sid, res_opt) in probe_results {
                match (sid, res_opt) {
                    (
                        Some(supplier_id),
                        Some(Ok(SingleUsageProbeOutcome::Found {
                            requests_24h,
                            errors_24h,
                            rate_limited_24h,
                            last_used_at,
                            status,
                            ..
                        })),
                    ) => {
                        let prev = local.supplier_info.as_ref();
                        let resolved_status =
                            status.or_else(|| prev.and_then(|p| p.status.clone()));
                        let tier_id = prev.and_then(|p| p.tier_id.clone());
                        let project_id = prev.and_then(|p| p.project_id.clone());
                        updates.insert(
                            local.id.clone(),
                            SupplierAccountInfo {
                                uploaded: true,
                                supplier_account_id: Some(supplier_id.clone()),
                                status: resolved_status.clone(),
                                tier_id: tier_id.clone(),
                                project_id: project_id.clone(),
                                schedulable: prev.and_then(|p| p.schedulable),
                                disabled: prev.and_then(|p| p.disabled),
                                requests_24h,
                                errors_24h,
                                rate_limited_24h,
                                uploaded_at: prev.and_then(|p| p.uploaded_at).or(Some(now)),
                                checked_at: Some(now),
                                last_error: None,
                            },
                        );
                        items.push(SupplierCheckItemResult {
                            local_account_id: local.id,
                            email: local.email,
                            uploaded: true,
                            supplier_account_id: Some(supplier_id),
                            status: resolved_status,
                            tier_id,
                            project_id,
                            schedulable: None,
                            disabled: None,
                            requests_24h,
                            errors_24h,
                            rate_limited_24h,
                            last_used_at,
                            matched_by: Some("usage_probe".to_string()),
                            error: None,
                        });
                    }
                    (Some(_), Some(Ok(SingleUsageProbeOutcome::NotFound))) | (None, _) => {
                        updates.insert(
                            local.id.clone(),
                            SupplierAccountInfo {
                                uploaded: false,
                                checked_at: Some(now),
                                ..Default::default()
                            },
                        );
                        items.push(SupplierCheckItemResult {
                            local_account_id: local.id,
                            email: local.email,
                            uploaded: false,
                            supplier_account_id: None,
                            status: None,
                            tier_id: None,
                            project_id: None,
                            schedulable: None,
                            disabled: None,
                            requests_24h: None,
                            errors_24h: None,
                            rate_limited_24h: None,
                            last_used_at: None,
                            matched_by: None,
                            error: None,
                        });
                    }
                    (Some(supplier_id), Some(Err(err))) => {
                        let prev_uploaded = local
                            .supplier_info
                            .as_ref()
                            .map(|s| s.uploaded)
                            .unwrap_or(false);
                        items.push(SupplierCheckItemResult {
                            local_account_id: local.id,
                            email: local.email,
                            uploaded: prev_uploaded,
                            supplier_account_id: Some(supplier_id),
                            status: None,
                            tier_id: None,
                            project_id: None,
                            schedulable: None,
                            disabled: None,
                            requests_24h: None,
                            errors_24h: None,
                            rate_limited_24h: None,
                            last_used_at: None,
                            matched_by: None,
                            error: Some(err),
                        });
                    }
                }
            }
        }
    }

    tokio::task::spawn_blocking(move || persist_supplier_info_updates(&updates))
        .await
        .map_err(|e| format!("保存上号检测状态任务失败: {}", e))??;

    let total_checked = items.len();
    let uploaded_count = items.iter().filter(|i| i.uploaded).count();
    let unuploaded_count = total_checked.saturating_sub(uploaded_count);
    let active_count = items
        .iter()
        .filter(|i| {
            i.uploaded
                && is_remote_status_healthy(i.status.as_deref(), i.disabled, i.schedulable)
        })
        .count();
    let abnormal_count = uploaded_count.saturating_sub(active_count);

    emit_supplier_progress(
        app_handle,
        &SupplierProgressEvent {
            phase: "checking".to_string(),
            current: total_checked,
            total: total_checked,
            created: 0,
            updated: uploaded_count,
            skipped: unuploaded_count,
            failed: 0,
            current_email: None,
        },
    );
    emit_accounts_changed(app_handle);

    logger::log_info(&format!(
        "[Supplier] 检测上号情况完成: 共检测 {} 个账号，已上台 {} 个（正常 {} / 异常 {}），未上台 {} 个",
        total_checked, uploaded_count, active_count, abnormal_count, unuploaded_count
    ));

    Ok(SupplierCheckResult {
        total_checked,
        uploaded_count,
        unuploaded_count,
        active_count,
        abnormal_count,
        remote_total,
        items,
    })
}

fn parse_ref_line_index(reference: Option<&str>) -> Option<usize> {
    let raw = reference?.trim();
    if raw.is_empty() {
        return None;
    }
    let digits = if let Some(rest) = raw.strip_prefix("line").or_else(|| raw.strip_prefix("Line")) {
        rest.trim()
    } else {
        raw
    };
    let line_1_based = digits.parse::<usize>().ok()?;
    line_1_based.checked_sub(1)
}

/// 【批量上号】：把所有（或选中的）未上台子账号通过 `refresh_token` 批量上传到台子里
pub async fn batch_upload_supplier_accounts_logic(
    app_handle: Option<&tauri::AppHandle>,
    req: BatchUploadSupplierRequest,
) -> Result<SupplierUploadResult, String> {
    let (base_url, api_key, on_conflict) = resolve_runtime_credentials(
        req.base_url.as_deref(),
        req.api_key.as_deref(),
        req.on_conflict.as_deref(),
    )?;
    let only_unuploaded = req.only_unuploaded.unwrap_or(true);
    let skip_abnormal = req.skip_abnormal.unwrap_or(false);
    let sync_before_upload = req.sync_before_upload.unwrap_or(only_unuploaded);

    // 1. 若只上传未上台子账号，先向台子同步一次最新状态，避免把已在台子上的账号重复上传，
    //    同时确保在台子侧被删除的账号能够被重新识别为“未上台子”并补传。
    if sync_before_upload {
        if let Err(e) = check_supplier_accounts_logic(
            app_handle,
            CheckSupplierRequest {
                account_ids: req.account_ids.clone(),
                verify_usage: Some(false),
                base_url: Some(base_url.clone()),
                api_key: Some(api_key.clone()),
            },
        )
        .await
        {
            // 若鉴权失败则直接报错中断；若仅列表接口不支持，继续按本地状态过滤上传
            if e.contains("鉴权失败") || e.contains("401") || e.contains("403") {
                return Err(e);
            }
            logger::log_warn(&format!(
                "[Supplier] 上号前预同步台子列表跳过，改用本地状态判定: {}",
                e
            ));
        }
    }

    let skip_ineligible = req.skip_ineligible.unwrap_or(true);
    let check_access_before_upload = req.check_access_before_upload.unwrap_or(false);

    // 若开启了“上号前自动检测反重力登录权限”，仅对尚未上台的候选账号执行一次权限检测
    if check_access_before_upload {
        let pre_accounts = tokio::task::spawn_blocking(account::list_accounts)
            .await
            .map_err(|e| format!("读取本地账号列表任务失败: {}", e))??;
        let pre_candidates = filter_target_accounts(pre_accounts, req.account_ids.as_deref());
        let ids_to_probe: Vec<String> = pre_candidates
            .into_iter()
            .filter(|a| {
                if only_unuploaded && a.supplier_info.as_ref().is_some_and(|s| s.uploaded) {
                    return false;
                }
                true
            })
            .map(|a| a.id)
            .collect();

        if !ids_to_probe.is_empty() {
            let _ = crate::modules::antigravity_access::check_antigravity_access_logic(
                app_handle,
                crate::modules::antigravity_access::CheckAntigravityAccessRequest {
                    account_ids: Some(ids_to_probe),
                    deep_probe: Some(true),
                    auto_onboard: Some(false),
                },
            )
            .await;
        }
    }

    let all_accounts = tokio::task::spawn_blocking(account::list_accounts)
        .await
        .map_err(|e| format!("读取本地账号列表任务失败: {}", e))??;
    let candidates = filter_target_accounts(all_accounts, req.account_ids.as_deref());
    let total_candidates = candidates.len();

    if total_candidates == 0 {
        return Ok(SupplierUploadResult {
            total_candidates: 0,
            already_uploaded_skipped: 0,
            total_uploaded_attempt: 0,
            created: 0,
            updated: 0,
            skipped: 0,
            failed: 0,
            items: Vec::new(),
        });
    }

    let now = chrono::Utc::now().timestamp();
    let mut already_uploaded_skipped = 0usize;
    let mut skipped_count = 0usize;
    let mut failed_count = 0usize;
    let mut result_items: Vec<SupplierUploadItemResult> = Vec::with_capacity(total_candidates);
    let mut to_upload: Vec<Account> = Vec::new();

    for acc in candidates {
        let is_uploaded = acc
            .supplier_info
            .as_ref()
            .map(|s| s.uploaded)
            .unwrap_or(false);

        if only_unuploaded && is_uploaded {
            already_uploaded_skipped += 1;
            let info = acc.supplier_info.as_ref();
            result_items.push(SupplierUploadItemResult {
                local_account_id: acc.id,
                email: acc.email,
                result: "already_uploaded".to_string(),
                supplier_account_id: info.and_then(|s| s.supplier_account_id.clone()),
                status: info.and_then(|s| s.status.clone()),
                tier_id: info.and_then(|s| s.tier_id.clone()),
                project_id: info.and_then(|s| s.project_id.clone()),
                warnings: Vec::new(),
                error: None,
            });
            continue;
        }

        if skip_ineligible {
            if let Some(ref access) = acc.antigravity_access {
                if !access.eligible && access.status != "unknown" {
                    skipped_count += 1;
                    let detail = access
                        .reason_message
                        .as_deref()
                        .or(access.reason_code.as_deref())
                        .unwrap_or(access.status.as_str());
                    result_items.push(SupplierUploadItemResult {
                        local_account_id: acc.id,
                        email: acc.email,
                        result: "skipped".to_string(),
                        supplier_account_id: None,
                        status: None,
                        tier_id: None,
                        project_id: None,
                        warnings: vec![format!(
                            "无反重力登录权限 ({})，已自动跳过上号",
                            detail
                        )],
                        error: None,
                    });
                    continue;
                }
            }
        }

        if skip_abnormal && account::is_account_hard_blocked(&acc, now) {
            skipped_count += 1;
            result_items.push(SupplierUploadItemResult {
                local_account_id: acc.id,
                email: acc.email,
                result: "skipped".to_string(),
                supplier_account_id: None,
                status: None,
                tier_id: None,
                project_id: None,
                warnings: vec!["本地账号处于异常/禁用/403锁定状态，已按设置跳过".to_string()],
                error: None,
            });
            continue;
        }

        if acc.token.refresh_token.trim().is_empty() {
            failed_count += 1;
            result_items.push(SupplierUploadItemResult {
                local_account_id: acc.id,
                email: acc.email,
                result: "failed".to_string(),
                supplier_account_id: None,
                status: None,
                tier_id: None,
                project_id: None,
                warnings: Vec::new(),
                error: Some("本地账号缺少 refresh_token，无法上传".to_string()),
            });
            continue;
        }

        to_upload.push(acc);
    }

    let total_uploaded_attempt = to_upload.len();
    if total_uploaded_attempt == 0 {
        return Ok(SupplierUploadResult {
            total_candidates,
            already_uploaded_skipped,
            total_uploaded_attempt: 0,
            created: 0,
            updated: 0,
            skipped: skipped_count,
            failed: failed_count,
            items: result_items,
        });
    }

    let client = build_supplier_http_client(&base_url, 60)?;
    let import_url = format!("{}/import/refresh-tokens", base_url);

    let mut created_count = 0usize;
    let mut updated_count = 0usize;
    let mut processed = 0usize;

    emit_supplier_progress(
        app_handle,
        &SupplierProgressEvent {
            phase: "uploading".to_string(),
            current: 0,
            total: total_uploaded_attempt,
            created: 0,
            updated: 0,
            skipped: skipped_count,
            failed: failed_count,
            current_email: to_upload.first().map(|a| a.email.clone()),
        },
    );

    for chunk in to_upload.chunks(SUPPLIER_UPLOAD_CHUNK_SIZE) {
        let refresh_tokens: Vec<String> = chunk
            .iter()
            .map(|a| a.token.refresh_token.trim().to_string())
            .collect();

        let payload = serde_json::json!({
            "refresh_tokens": refresh_tokens,
            "on_conflict": on_conflict,
        });

        let send_res = apply_supplier_auth(client.post(&import_url), &api_key)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .json(&payload)
            .send()
            .await;

        let mut chunk_updates: HashMap<String, SupplierAccountInfo> =
            HashMap::with_capacity(chunk.len());
        let batch_now = chrono::Utc::now().timestamp();

        match send_res {
            Ok(resp) => {
                let status = resp.status();
                let body_text = resp.text().await.unwrap_or_default();

                if !status.is_success() {
                    let err_msg = extract_error_message(status, &body_text);
                    if (status == reqwest::StatusCode::UNAUTHORIZED
                        || status == reqwest::StatusCode::FORBIDDEN)
                        && processed == 0
                    {
                        return Err(format!("台子上号鉴权失败（{}）", err_msg));
                    }

                    for acc in chunk {
                        failed_count += 1;
                        let mut prev = acc.supplier_info.clone().unwrap_or_default();
                        prev.checked_at = Some(batch_now);
                        prev.last_error = Some(err_msg.clone());
                        chunk_updates.insert(acc.id.clone(), prev);

                        result_items.push(SupplierUploadItemResult {
                            local_account_id: acc.id.clone(),
                            email: acc.email.clone(),
                            result: "failed".to_string(),
                            supplier_account_id: None,
                            status: None,
                            tier_id: None,
                            project_id: None,
                            warnings: Vec::new(),
                            error: Some(err_msg.clone()),
                        });
                    }
                } else {
                    match serde_json::from_str::<RemoteImportResponse>(&body_text) {
                        Ok(parsed) => {
                            let mut assigned: Vec<Option<RemoteImportItem>> =
                                vec![None; chunk.len()];
                            let mut unmatched_items: Vec<RemoteImportItem> = Vec::new();

                            let email_to_chunk_idx: HashMap<String, usize> = chunk
                                .iter()
                                .enumerate()
                                .map(|(idx, a)| (a.email.trim().to_ascii_lowercase(), idx))
                                .collect();

                            for remote_item in parsed.items {
                                // 1. 优先通过 "ref": "line N" 精确映射回本批次对应位置
                                if let Some(line_idx) =
                                    parse_ref_line_index(remote_item.reference.as_deref())
                                {
                                    if line_idx < chunk.len() && assigned[line_idx].is_none() {
                                        assigned[line_idx] = Some(remote_item);
                                        continue;
                                    }
                                }
                                // 2. 其次通过返回邮箱映射
                                if let Some(ref em) = remote_item.email {
                                    let key = em.trim().to_ascii_lowercase();
                                    if !key.is_empty() {
                                        if let Some(&idx) = email_to_chunk_idx.get(&key) {
                                            if assigned[idx].is_none() {
                                                assigned[idx] = Some(remote_item);
                                                continue;
                                            }
                                        }
                                    }
                                }
                                unmatched_items.push(remote_item);
                            }

                            // 3. 兜底按顺序填充尚未匹配的空槽位
                            let mut fallback_iter = unmatched_items.into_iter();
                            for slot in &mut assigned {
                                if slot.is_none() {
                                    *slot = fallback_iter.next();
                                }
                            }

                            for (idx, acc) in chunk.iter().enumerate() {
                                if let Some(item) = assigned[idx].take() {
                                    let norm_res = item.result.trim().to_ascii_lowercase();
                                    let is_success = matches!(
                                        norm_res.as_str(),
                                        "created" | "updated" | "ok" | "success"
                                    ) || (norm_res == "skipped"
                                        && item.error.is_none());

                                    match norm_res.as_str() {
                                        "created" => created_count += 1,
                                        "updated" => updated_count += 1,
                                        "skipped" if item.error.is_none() => skipped_count += 1,
                                        _ if is_success => created_count += 1,
                                        _ => failed_count += 1,
                                    }

                                    let err_detail = if is_success {
                                        None
                                    } else {
                                        Some(item.error.clone().unwrap_or_else(|| {
                                            if !item.warnings.is_empty() {
                                                item.warnings.join("; ")
                                            } else {
                                                format!("上号结果: {}", item.result)
                                            }
                                        }))
                                    };

                                    let prev = acc.supplier_info.as_ref();
                                    let supplier_id = item
                                        .account_id
                                        .clone()
                                        .filter(|s| !s.trim().is_empty())
                                        .or_else(|| {
                                            prev.and_then(|p| p.supplier_account_id.clone())
                                        });

                                    chunk_updates.insert(
                                        acc.id.clone(),
                                        SupplierAccountInfo {
                                            uploaded: is_success
                                                || prev.map(|p| p.uploaded).unwrap_or(false),
                                            supplier_account_id: supplier_id.clone(),
                                            status: item
                                                .status
                                                .clone()
                                                .or_else(|| prev.and_then(|p| p.status.clone())),
                                            tier_id: item
                                                .tier_id
                                                .clone()
                                                .or_else(|| prev.and_then(|p| p.tier_id.clone())),
                                            project_id: item.project_id.clone().or_else(|| {
                                                prev.and_then(|p| p.project_id.clone())
                                            }),
                                            schedulable: prev.and_then(|p| p.schedulable),
                                            disabled: prev.and_then(|p| p.disabled),
                                            requests_24h: prev.and_then(|p| p.requests_24h),
                                            errors_24h: prev.and_then(|p| p.errors_24h),
                                            rate_limited_24h: prev.and_then(|p| p.rate_limited_24h),
                                            uploaded_at: if is_success {
                                                Some(batch_now)
                                            } else {
                                                prev.and_then(|p| p.uploaded_at)
                                            },
                                            checked_at: Some(batch_now),
                                            last_error: err_detail.clone(),
                                        },
                                    );

                                    result_items.push(SupplierUploadItemResult {
                                        local_account_id: acc.id.clone(),
                                        email: acc.email.clone(),
                                        result: if norm_res.is_empty() {
                                            if is_success {
                                                "created".to_string()
                                            } else {
                                                "failed".to_string()
                                            }
                                        } else {
                                            norm_res
                                        },
                                        supplier_account_id: supplier_id,
                                        status: item.status,
                                        tier_id: item.tier_id,
                                        project_id: item.project_id,
                                        warnings: item.warnings,
                                        error: err_detail,
                                    });
                                } else {
                                    failed_count += 1;
                                    let msg = "台子返回结果中未找到该账号对应条目".to_string();
                                    let mut prev = acc.supplier_info.clone().unwrap_or_default();
                                    prev.checked_at = Some(batch_now);
                                    prev.last_error = Some(msg.clone());
                                    chunk_updates.insert(acc.id.clone(), prev);

                                    result_items.push(SupplierUploadItemResult {
                                        local_account_id: acc.id.clone(),
                                        email: acc.email.clone(),
                                        result: "failed".to_string(),
                                        supplier_account_id: None,
                                        status: None,
                                        tier_id: None,
                                        project_id: None,
                                        warnings: Vec::new(),
                                        error: Some(msg),
                                    });
                                }
                            }
                        }
                        Err(parse_err) => {
                            let msg = format!("解析台子上号返回 JSON 失败: {}", parse_err);
                            for acc in chunk {
                                failed_count += 1;
                                result_items.push(SupplierUploadItemResult {
                                    local_account_id: acc.id.clone(),
                                    email: acc.email.clone(),
                                    result: "failed".to_string(),
                                    supplier_account_id: None,
                                    status: None,
                                    tier_id: None,
                                    project_id: None,
                                    warnings: Vec::new(),
                                    error: Some(msg.clone()),
                                });
                            }
                        }
                    }
                }
            }
            Err(net_err) => {
                let msg = format!("请求台子上号接口失败: {}", net_err);
                for acc in chunk {
                    failed_count += 1;
                    let mut prev = acc.supplier_info.clone().unwrap_or_default();
                    prev.checked_at = Some(batch_now);
                    prev.last_error = Some(msg.clone());
                    chunk_updates.insert(acc.id.clone(), prev);

                    result_items.push(SupplierUploadItemResult {
                        local_account_id: acc.id.clone(),
                        email: acc.email.clone(),
                        result: "failed".to_string(),
                        supplier_account_id: None,
                        status: None,
                        tier_id: None,
                        project_id: None,
                        warnings: Vec::new(),
                        error: Some(msg.clone()),
                    });
                }
            }
        }

        if !chunk_updates.is_empty() {
            tokio::task::spawn_blocking(move || persist_supplier_info_updates(&chunk_updates))
                .await
                .map_err(|e| format!("持久化上号结果任务失败: {}", e))??;
        }

        processed += chunk.len();
        emit_supplier_progress(
            app_handle,
            &SupplierProgressEvent {
                phase: "uploading".to_string(),
                current: processed,
                total: total_uploaded_attempt,
                created: created_count,
                updated: updated_count,
                skipped: skipped_count,
                failed: failed_count,
                current_email: chunk.last().map(|a| a.email.clone()),
            },
        );
    }

    emit_accounts_changed(app_handle);

    logger::log_info(&format!(
        "[Supplier] 批量上号完成: 候选 {}，已上台跳过 {}，本次提交 {}（新增 {} / 更新 {} / 跳过 {} / 失败 {}）",
        total_candidates,
        already_uploaded_skipped,
        total_uploaded_attempt,
        created_count,
        updated_count,
        skipped_count,
        failed_count
    ));

    Ok(SupplierUploadResult {
        total_candidates,
        already_uploaded_skipped,
        total_uploaded_attempt,
        created: created_count,
        updated: updated_count,
        skipped: skipped_count,
        failed: failed_count,
        items: result_items,
    })
}

/// 查询单个账号在台子上的实时用量与状态 (`GET /accounts/ACCOUNT_ID/usage?range=24h`)
pub async fn query_supplier_account_usage_logic(
    app_handle: Option<&tauri::AppHandle>,
    req: QuerySupplierUsageRequest,
) -> Result<SupplierSingleUsageResult, String> {
    let (base_url, api_key, _) = resolve_runtime_credentials(
        req.base_url.as_deref(),
        req.api_key.as_deref(),
        None,
    )?;
    let range = req
        .range
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("24h")
        .to_string();

    let local_id = req.account_id.trim().to_string();
    let local_acc = tokio::task::spawn_blocking(move || account::load_account(&local_id))
        .await
        .map_err(|e| format!("读取本地账号失败: {}", e))??;

    let client = build_supplier_http_client(&base_url, 20)?;

    // 若本地尚未缓存台子端的 `ag-...` account_id，先按邮箱从 `/accounts` 自动解析一次
    let mut supplier_account_id = local_acc
        .supplier_info
        .as_ref()
        .and_then(|s| s.supplier_account_id.clone())
        .filter(|s| !s.trim().is_empty());

    if supplier_account_id.is_none() {
        if let FetchRemoteAccountsOutcome::Listed(remotes) =
            fetch_all_remote_supplier_accounts(&client, &base_url, &api_key).await?
        {
            let mut by_id = HashMap::new();
            let mut by_email = HashMap::new();
            for (idx, r) in remotes.iter().enumerate() {
                if !r.id.trim().is_empty() {
                    by_id.entry(r.id.trim().to_string()).or_insert(idx);
                }
                if !r.email.trim().is_empty() {
                    by_email
                        .entry(r.email.trim().to_ascii_lowercase())
                        .or_insert(idx);
                }
            }
            if let Some((matched, _)) =
                match_local_to_remote(&local_acc, &remotes, &by_id, &by_email)
            {
                if !matched.id.trim().is_empty() {
                    supplier_account_id = Some(matched.id.trim().to_string());
                }
            }
        }
    }

    let Some(sid) = supplier_account_id else {
        return Err(format!(
            "账号 {} 尚未上到台子（未找到对应的台子 ACCOUNT_ID）",
            local_acc.email
        ));
    };

    let now = chrono::Utc::now().timestamp();
    let outcome = fetch_single_account_usage(&client, &base_url, &api_key, &sid, &range).await?;

    match outcome {
        SingleUsageProbeOutcome::Found {
            requests_24h,
            errors_24h,
            rate_limited_24h,
            status,
            raw,
            ..
        } => {
            let mut info = local_acc.supplier_info.clone().unwrap_or_default();
            info.uploaded = true;
            info.supplier_account_id = Some(sid.clone());
            if status.is_some() {
                info.status = status;
            }
            if requests_24h.is_some() {
                info.requests_24h = requests_24h;
            }
            if errors_24h.is_some() {
                info.errors_24h = errors_24h;
            }
            if rate_limited_24h.is_some() {
                info.rate_limited_24h = rate_limited_24h;
            }
            if info.uploaded_at.is_none() {
                info.uploaded_at = Some(now);
            }
            info.checked_at = Some(now);
            info.last_error = None;

            let mut updates = HashMap::new();
            updates.insert(local_acc.id.clone(), info);
            tokio::task::spawn_blocking(move || persist_supplier_info_updates(&updates))
                .await
                .map_err(|e| format!("保存账号用量状态失败: {}", e))??;
            emit_accounts_changed(app_handle);

            Ok(SupplierSingleUsageResult {
                local_account_id: local_acc.id,
                supplier_account_id: sid,
                email: local_acc.email,
                range,
                uploaded: true,
                requests_24h,
                errors_24h,
                rate_limited_24h,
                raw,
            })
        }
        SingleUsageProbeOutcome::NotFound => {
            let mut info = SupplierAccountInfo::default();
            info.uploaded = false;
            info.checked_at = Some(now);
            let mut updates = HashMap::new();
            updates.insert(local_acc.id.clone(), info);
            let _ = tokio::task::spawn_blocking(move || persist_supplier_info_updates(&updates)).await;
            emit_accounts_changed(app_handle);

            Ok(SupplierSingleUsageResult {
                local_account_id: local_acc.id,
                supplier_account_id: sid,
                email: local_acc.email,
                range,
                uploaded: false,
                requests_24h: None,
                errors_24h: None,
                rate_limited_24h: None,
                raw: serde_json::json!({ "uploaded": false }),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::TokenData;
    use crate::modules::config::TestDataDirGuard;
    use axum::{
        extract::{Path, State},
        http::{HeaderMap, StatusCode},
        response::{IntoResponse, Json},
        routing::{get, post},
        Router,
    };
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct MockSupplierState {
        remote_accounts: Mutex<Vec<serde_json::Value>>,
        imported_batches: Mutex<Vec<Vec<String>>>,
    }

    fn verify_bearer(headers: &HeaderMap) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
        let auth = headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if auth == "Bearer yfp_mock_secret_123" {
            Ok(())
        } else {
            Err((
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({ "error": "invalid bearer token" })),
            ))
        }
    }

    async fn mock_list_accounts(
        State(state): State<Arc<MockSupplierState>>,
        headers: HeaderMap,
    ) -> impl IntoResponse {
        if let Err(err) = verify_bearer(&headers) {
            return err.into_response();
        }
        let items = state.remote_accounts.lock().unwrap().clone();
        let count = items.len();
        Json(serde_json::json!({
            "facets": { "all": count },
            "items": items,
        }))
        .into_response()
    }

    async fn mock_import_refresh_tokens(
        State(state): State<Arc<MockSupplierState>>,
        headers: HeaderMap,
        Json(body): Json<serde_json::Value>,
    ) -> impl IntoResponse {
        if let Err(err) = verify_bearer(&headers) {
            return err.into_response();
        }
        let tokens: Vec<String> = body
            .get("refresh_tokens")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        assert_eq!(
            body.get("on_conflict").and_then(|v| v.as_str()),
            Some("update")
        );

        state.imported_batches.lock().unwrap().push(tokens.clone());

        let mut items = Vec::new();
        let mut created = 0usize;
        let mut failed = 0usize;
        let mut remotes = state.remote_accounts.lock().unwrap();

        for (i, rt) in tokens.iter().enumerate() {
            let line_ref = format!("line {}", i + 1);
            if rt.contains("bad_rt") {
                failed += 1;
                items.push(serde_json::json!({
                    "ref": line_ref,
                    "result": "failed",
                    "error": "invalid_grant",
                    "warnings": []
                }));
            } else {
                created += 1;
                let idx = remotes.len() + 1;
                let ag_id = format!("ag-new-{}", idx);
                // Map rt suffix to email in mock
                let email = if rt.contains("user2") {
                    "user2@gmail.com"
                } else {
                    "user3@gmail.com"
                };
                remotes.push(serde_json::json!({
                    "id": ag_id,
                    "provider": "antigravity",
                    "email": email,
                    "project_id": "proj-mock",
                    "tier_id": "g1-pro-tier",
                    "status": "active",
                    "schedulable": true,
                    "disabled": false,
                    "usage": {
                        "requests_24h": 5,
                        "errors_24h": 0,
                        "rate_limited_24h": 0
                    }
                }));
                items.push(serde_json::json!({
                    "ref": line_ref,
                    "result": "created",
                    "account_id": ag_id,
                    "email": email,
                    "status": "active",
                    "tier_id": "g1-pro-tier",
                    "project_id": "proj-mock",
                    "warnings": []
                }));
            }
        }

        Json(serde_json::json!({
            "total": tokens.len(),
            "created": created,
            "updated": 0,
            "skipped": 0,
            "failed": failed,
            "items": items
        }))
        .into_response()
    }

    async fn mock_account_usage(
        State(state): State<Arc<MockSupplierState>>,
        headers: HeaderMap,
        Path(account_id): Path<String>,
    ) -> impl IntoResponse {
        if let Err(err) = verify_bearer(&headers) {
            return err.into_response();
        }
        let remotes = state.remote_accounts.lock().unwrap();
        if remotes
            .iter()
            .any(|r| r.get("id").and_then(|v| v.as_str()) == Some(account_id.as_str()))
        {
            Json(serde_json::json!({
                "account_id": account_id,
                "range": "24h",
                "requests_24h": 42,
                "errors_24h": 1,
                "rate_limited_24h": 0
            }))
            .into_response()
        } else {
            (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": "account not found" })),
            )
                .into_response()
        }
    }

    fn seed_local_account(email: &str, refresh_token: &str) -> Account {
        let token = TokenData::new(
            "acc_tok".to_string(),
            refresh_token.to_string(),
            3600,
            Some(email.to_string()),
            None,
            None,
            false,
            None,
        );
        account::upsert_account(email.to_string(), None, token).expect("seed local account")
    }

    #[test]
    fn test_clean_bearer_and_ref_line_parsing() {
        assert_eq!(clean_bearer_prefix("Bearer yfp_abc123"), "yfp_abc123");
        assert_eq!(clean_bearer_prefix("  bearer   yfp_xyz "), "yfp_xyz");
        assert_eq!(clean_bearer_prefix("yfp_raw"), "yfp_raw");

        assert_eq!(parse_ref_line_index(Some("line 1")), Some(0));
        assert_eq!(parse_ref_line_index(Some("Line 20")), Some(19));
        assert_eq!(parse_ref_line_index(Some("line 0")), None);
        assert_eq!(parse_ref_line_index(None), None);

        assert!(match_masked_refresh_token(
            "1//06tABCDEFGH12345BFes",
            "1//06t****BFes"
        ));
        assert!(!match_masked_refresh_token(
            "1//06tABCDEFGH12345XXXX",
            "1//06t****BFes"
        ));
    }

    #[tokio::test]
    async fn test_check_and_batch_upload_unuploaded_accounts_end_to_end() {
        let _guard = TestDataDirGuard::new("supplier_e2e");

        // 1. Seed 3 local accounts:
        //    - user1@gmail.com: already on the supplier platform
        //    - user2@gmail.com: not yet uploaded, valid refresh_token
        //    - bad@gmail.com: not yet uploaded, invalid refresh_token -> should record failure cleanly
        let acc1 = seed_local_account("user1@gmail.com", "1//0g_valid_user1_token");
        let acc2 = seed_local_account("user2@gmail.com", "1//0g_valid_user2_token");
        let acc_bad = seed_local_account("bad@gmail.com", "1//0g_bad_rt_token");

        // 2. Start local mock supplier API server
        let mock_state = Arc::new(MockSupplierState {
            remote_accounts: Mutex::new(vec![serde_json::json!({
                "id": "ag-existing-1",
                "provider": "antigravity",
                "email": "user1@gmail.com",
                "project_id": "aicode-consumers",
                "tier_id": "g1-ultra-tier",
                "status": "active",
                "schedulable": true,
                "disabled": false,
                "refresh_token": "1//0g_****oken",
                "usage": {
                    "requests_24h": 12,
                    "errors_24h": 0,
                    "rate_limited_24h": 0
                }
            })]),
            imported_batches: Mutex::new(Vec::new()),
        });

        let app = Router::new()
            .route("/api/supplier/accounts", get(mock_list_accounts))
            .route(
                "/api/supplier/import/refresh-tokens",
                post(mock_import_refresh_tokens),
            )
            .route(
                "/api/supplier/accounts/:id/usage",
                get(mock_account_usage),
            )
            .with_state(mock_state.clone());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_task = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let base_url = format!("http://{}/api/supplier", addr);
        save_supplier_config(SupplierConfigPatch {
            base_url: Some(base_url.clone()),
            api_key: Some("Bearer yfp_mock_secret_123".to_string()),
            on_conflict: Some("update".to_string()),
        })
        .await
        .expect("save supplier config");

        // 3. Test 【检测上号情况】 before batch upload
        let initial_check = check_supplier_accounts_logic(None, CheckSupplierRequest::default())
            .await
            .expect("initial check");
        assert_eq!(initial_check.total_checked, 3);
        assert_eq!(initial_check.uploaded_count, 1);
        assert_eq!(initial_check.unuploaded_count, 2);

        let reloaded1 = account::load_account(&acc1.id).unwrap();
        assert!(reloaded1.supplier_info.as_ref().unwrap().uploaded);
        assert_eq!(
            reloaded1
                .supplier_info
                .as_ref()
                .unwrap()
                .supplier_account_id
                .as_deref(),
            Some("ag-existing-1")
        );

        // 4. Test 【批量上号】 (only_unuploaded = true):
        //    Must skip user1@gmail.com (already on platform) and only upload user2 + bad!
        let upload_res =
            batch_upload_supplier_accounts_logic(None, BatchUploadSupplierRequest::default())
                .await
                .expect("batch upload");
        assert_eq!(upload_res.total_candidates, 3);
        assert_eq!(upload_res.already_uploaded_skipped, 1);
        assert_eq!(upload_res.total_uploaded_attempt, 2);
        assert_eq!(upload_res.created, 1);
        assert_eq!(upload_res.failed, 1);

        // Verify exact refresh_tokens sent to supplier POST endpoint
        {
            let batches = mock_state.imported_batches.lock().unwrap();
            assert_eq!(batches.len(), 1);
            assert_eq!(
                batches[0],
                vec![
                    "1//0g_valid_user2_token".to_string(),
                    "1//0g_bad_rt_token".to_string()
                ]
            );
        }

        // Verify local persistence of user2 (uploaded=true) and bad (uploaded=false, last_error=invalid_grant)
        let reloaded2 = account::load_account(&acc2.id).unwrap();
        let info2 = reloaded2.supplier_info.expect("acc2 supplier_info");
        assert!(info2.uploaded);
        assert_eq!(info2.supplier_account_id.as_deref(), Some("ag-new-2"));
        assert_eq!(info2.tier_id.as_deref(), Some("g1-pro-tier"));

        let reloaded_bad = account::load_account(&acc_bad.id).unwrap();
        let info_bad = reloaded_bad.supplier_info.expect("acc_bad supplier_info");
        assert!(!info_bad.uploaded);
        assert_eq!(info_bad.last_error.as_deref(), Some("invalid_grant"));

        // 5. Test single-account 24h usage query (`GET /accounts/ACCOUNT_ID/usage?range=24h`)
        let usage_res = query_supplier_account_usage_logic(
            None,
            QuerySupplierUsageRequest {
                account_id: acc2.id.clone(),
                range: Some("24h".to_string()),
                base_url: None,
                api_key: None,
            },
        )
        .await
        .expect("query single account usage");
        assert!(usage_res.uploaded);
        assert_eq!(usage_res.supplier_account_id, "ag-new-2");
        assert_eq!(usage_res.requests_24h, Some(42));
        assert_eq!(usage_res.errors_24h, Some(1));

        server_task.abort();
    }
}
