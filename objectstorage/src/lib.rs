use std::cell::RefCell;
use std::iter;
use std::rc::Rc;

use higress_wasm_rust::log::Log;
use higress_wasm_rust::plugin_wrapper::{HttpContextWrapper, RootContextWrapper};
use higress_wasm_rust::rule_matcher::{RuleMatcher, SharedRuleMatcher};
use proxy_wasm::traits::{Context, HttpContext, RootContext};
use proxy_wasm::types::{ContextType, HeaderAction, LogLevel};
use serde::Deserialize;
use serde_json::{Map, Value, from_slice};

const HEADER_CONTENT_DISPOSITION: &str = "content-disposition";
const ATTACHMENT: &str = "attachment";

proxy_wasm::main! {{
    proxy_wasm::set_log_level(LogLevel::Info);
    proxy_wasm::set_root_context(|_| -> Box<dyn RootContext> {
        Box::new(ObjectStorageRoot::default())
    });
}}

#[derive(Clone, Deserialize)]
struct PluginConfig {
    #[serde(default = "default_enable_content_disposition")]
    enable_content_disposition: bool,
    #[serde(default)]
    domain: String,
    #[serde(default)]
    domains: Vec<String>,
    #[serde(default)]
    path_prefix: String,
    #[serde(default)]
    path_prefixes: Vec<String>,
}

impl Default for PluginConfig {
    fn default() -> Self {
        Self {
            enable_content_disposition: default_enable_content_disposition(),
            domain: String::new(),
            domains: Vec::new(),
            path_prefix: String::new(),
            path_prefixes: Vec::new(),
        }
    }
}

struct ObjectStorageRoot {
    rule_matcher: SharedRuleMatcher<PluginConfig>,
    log: Log,
}

impl Default for ObjectStorageRoot {
    fn default() -> Self {
        Self {
            rule_matcher: Rc::new(RefCell::new(RuleMatcher::default())),
            log: Log::new("objectstorage".to_string()),
        }
    }
}

impl Context for ObjectStorageRoot {}

impl RootContext for ObjectStorageRoot {
    fn get_type(&self) -> Option<ContextType> {
        Some(ContextType::HttpContext)
    }

    fn on_configure(&mut self, _: usize) -> bool {
        let mut rule_matcher = self.rule_matcher.borrow_mut();
        *rule_matcher = RuleMatcher::default();

        let value = match self.get_plugin_configuration() {
            Some(config) if !config.is_empty() => match from_slice::<Value>(&config) {
                Ok(value) => value,
                Err(err) => {
                    self.log.error(
                        format!("cannot parse plugin configuration JSON string: {err}").as_str(),
                    );
                    return false;
                }
            },
            _ => Value::Object(Map::new()),
        };

        if let Err(err) = rule_matcher.parse_rule_config(&value) {
            self.log
                .error(format!("parse_rule_config fail {err}").as_str());
            return false;
        }

        true
    }

    fn create_http_context(&self, context_id: u32) -> Option<Box<dyn HttpContext>> {
        self.create_http_context_use_wrapper(context_id)
    }
}

impl RootContextWrapper<PluginConfig> for ObjectStorageRoot {
    fn rule_matcher(&self) -> &SharedRuleMatcher<PluginConfig> {
        &self.rule_matcher
    }

    fn create_http_context_wrapper(
        &self,
        _context_id: u32,
    ) -> Option<Box<dyn HttpContextWrapper<PluginConfig>>> {
        Some(Box::new(ObjectStorageHttp::default()))
    }
}

#[derive(Default)]
struct ObjectStorageHttp {
    config: PluginConfig,
    should_handle_response: bool,
}

impl Context for ObjectStorageHttp {}

impl HttpContext for ObjectStorageHttp {}

impl HttpContextWrapper<PluginConfig> for ObjectStorageHttp {
    fn on_config(&mut self, config: Rc<PluginConfig>) {
        self.config = (*config).clone();
        self.should_handle_response = false;
    }

    fn on_http_request_complete_headers(
        &mut self,
        headers: &multimap::MultiMap<String, String>,
    ) -> HeaderAction {
        let authority = headers
            .get(":authority")
            .map(String::as_str)
            .unwrap_or_default();
        let path = headers.get(":path").map(String::as_str).unwrap_or_default();
        self.should_handle_response = should_handle_request(&self.config, authority, path);
        HeaderAction::Continue
    }

    fn on_http_response_complete_headers(
        &mut self,
        headers: &multimap::MultiMap<String, String>,
    ) -> HeaderAction {
        if !self.should_handle_response {
            return HeaderAction::Continue;
        }

        if is_redirect_response(headers.get(":status").map(String::as_str)) {
            return HeaderAction::Continue;
        }

        let current = self.get_http_response_header(HEADER_CONTENT_DISPOSITION);
        if should_force_attachment(current.as_deref()) {
            self.set_http_response_header(HEADER_CONTENT_DISPOSITION, Some(ATTACHMENT));
        }

        HeaderAction::Continue
    }
}

fn should_force_attachment(current: Option<&str>) -> bool {
    !current.is_some_and(is_attachment_content_disposition)
}

fn should_handle_request(config: &PluginConfig, authority: &str, path: &str) -> bool {
    if !config.enable_content_disposition {
        return false;
    }

    should_handle_host(config, authority) && should_handle_path(config, path)
}

fn should_handle_host(config: &PluginConfig, authority: &str) -> bool {
    let request_host = normalize_host(authority);
    if request_host.is_empty() {
        return false;
    }

    iter::once(config.domain.as_str())
        .chain(config.domains.iter().map(String::as_str))
        .map(normalize_host)
        .any(|configured_host| !configured_host.is_empty() && configured_host == request_host)
}

fn should_handle_path(config: &PluginConfig, path: &str) -> bool {
    let request_path = normalize_request_path(path);
    if request_path.is_empty() {
        return false;
    }

    let prefixes = iter::once(config.path_prefix.as_str())
        .chain(config.path_prefixes.iter().map(String::as_str))
        .map(normalize_path_prefix)
        .filter(|prefix| !prefix.is_empty())
        .collect::<Vec<_>>();

    if prefixes.is_empty() {
        return true;
    }

    prefixes
        .into_iter()
        .any(|prefix| request_path.starts_with(prefix.as_str()))
}

fn is_attachment_content_disposition(value: &str) -> bool {
    let disposition = value
        .split_once(';')
        .map_or(value, |(disposition, _)| disposition)
        .trim();

    disposition.eq_ignore_ascii_case(ATTACHMENT)
}

fn default_enable_content_disposition() -> bool {
    false
}

fn is_redirect_response(status: Option<&str>) -> bool {
    status
        .and_then(|status| status.trim().parse::<u16>().ok())
        .is_some_and(|status| (300..400).contains(&status))
}

fn normalize_host(authority: &str) -> String {
    let authority = authority.trim();
    if authority.is_empty() {
        return String::new();
    }

    let host = if let Some(port_start) = authority.rfind(':') {
        let v6_end_index = authority.rfind(']');
        if v6_end_index.is_none_or(|idx| idx < port_start) && port_start < authority.len() {
            &authority[..port_start]
        } else {
            authority
        }
    } else {
        authority
    };

    host.trim_end_matches('.').to_ascii_lowercase()
}

fn normalize_request_path(path: &str) -> String {
    path.trim()
        .split_once('?')
        .map_or(path.trim(), |(path, _)| path)
        .trim()
        .to_string()
}

fn normalize_path_prefix(prefix: &str) -> String {
    let prefix = prefix.trim();
    if prefix.is_empty() {
        return String::new();
    }

    if prefix.starts_with('/') {
        prefix.to_string()
    } else {
        format!("/{}", prefix)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        PluginConfig, is_attachment_content_disposition, is_redirect_response, normalize_host,
        normalize_path_prefix, normalize_request_path, should_force_attachment, should_handle_host,
        should_handle_path, should_handle_request,
    };

    #[test]
    fn force_attachment_when_header_missing() {
        assert!(should_force_attachment(None));
    }

    #[test]
    fn force_attachment_when_disposition_is_not_attachment() {
        assert!(should_force_attachment(Some("inline")));
        assert!(should_force_attachment(Some(
            "inline; filename=\"demo.txt\""
        )));
        assert!(should_force_attachment(Some("")));
    }

    #[test]
    fn preserve_existing_attachment_value_and_parameters() {
        assert!(is_attachment_content_disposition("attachment"));
        assert!(is_attachment_content_disposition("Attachment"));
        assert!(is_attachment_content_disposition(
            "attachment; filename=\"demo.txt\""
        ));
        assert!(is_attachment_content_disposition(
            " attachment ; filename*=UTF-8''demo.txt "
        ));
        assert!(!should_force_attachment(Some(
            "attachment; filename=\"demo.txt\""
        )));
    }

    #[test]
    fn only_handle_configured_domain() {
        let config = PluginConfig {
            enable_content_disposition: true,
            domain: "download.example.com".to_string(),
            domains: Vec::new(),
            path_prefix: String::new(),
            path_prefixes: Vec::new(),
        };

        assert!(should_handle_host(&config, "download.example.com"));
        assert!(should_handle_host(&config, "DOWNLOAD.EXAMPLE.COM:443"));
        assert!(!should_handle_host(&config, "api.example.com"));
    }

    #[test]
    fn support_multiple_domains() {
        let config = PluginConfig {
            enable_content_disposition: true,
            domain: String::new(),
            domains: vec!["a.example.com".to_string(), "b.example.com".to_string()],
            path_prefix: String::new(),
            path_prefixes: Vec::new(),
        };

        assert!(should_handle_host(&config, "a.example.com"));
        assert!(should_handle_host(&config, "b.example.com:8443"));
        assert!(!should_handle_host(&config, "c.example.com"));
    }

    #[test]
    fn empty_domain_config_disables_plugin() {
        let config = PluginConfig::default();

        assert!(!should_handle_host(&config, "download.example.com"));
    }

    #[test]
    fn feature_flag_can_disable_content_disposition_rewrite() {
        let config = PluginConfig {
            enable_content_disposition: false,
            domain: "download.example.com".to_string(),
            domains: Vec::new(),
            path_prefix: String::new(),
            path_prefixes: Vec::new(),
        };

        assert!(!should_handle_request(
            &config,
            "download.example.com",
            "/bucket/file.pdf"
        ));
    }

    #[test]
    fn feature_flag_defaults_to_disabled() {
        let config = PluginConfig {
            domain: "download.example.com".to_string(),
            ..PluginConfig::default()
        };

        assert!(!config.enable_content_disposition);
        assert!(!should_handle_request(
            &config,
            "download.example.com",
            "/bucket/file.pdf"
        ));
    }

    #[test]
    fn normalize_host_ignores_port_and_trailing_dot() {
        assert_eq!(
            normalize_host("download.example.com:443"),
            "download.example.com"
        );
        assert_eq!(
            normalize_host("download.example.com."),
            "download.example.com"
        );
    }

    #[test]
    fn path_prefix_defaults_to_all_paths_when_not_configured() {
        let config = PluginConfig {
            enable_content_disposition: true,
            domain: "download.example.com".to_string(),
            ..PluginConfig::default()
        };

        assert!(should_handle_request(
            &config,
            "download.example.com",
            "/bucket/file.pdf"
        ));
    }

    #[test]
    fn only_handle_configured_path_prefix() {
        let config = PluginConfig {
            enable_content_disposition: true,
            domain: "download.example.com".to_string(),
            path_prefix: "/bucket/private/".to_string(),
            ..PluginConfig::default()
        };

        assert!(should_handle_path(&config, "/bucket/private/file.pdf"));
        assert!(should_handle_path(
            &config,
            "/bucket/private/file.pdf?download=1"
        ));
        assert!(!should_handle_path(&config, "/bucket/public/file.pdf"));
        assert!(should_handle_request(
            &config,
            "download.example.com",
            "/bucket/private/file.pdf"
        ));
        assert!(!should_handle_request(
            &config,
            "download.example.com",
            "/bucket/public/file.pdf"
        ));
    }

    #[test]
    fn support_multiple_path_prefixes() {
        let config = PluginConfig {
            enable_content_disposition: true,
            domain: "download.example.com".to_string(),
            path_prefixes: vec!["/a/".to_string(), "b/".to_string()],
            ..PluginConfig::default()
        };

        assert!(should_handle_path(&config, "/a/file.txt"));
        assert!(should_handle_path(&config, "/b/file.txt"));
        assert!(!should_handle_path(&config, "/c/file.txt"));
    }

    #[test]
    fn redirect_responses_are_skipped() {
        assert!(is_redirect_response(Some("302")));
        assert!(is_redirect_response(Some(" 307 ")));
        assert!(!is_redirect_response(Some("200")));
        assert!(!is_redirect_response(Some("404")));
        assert!(!is_redirect_response(None));
    }

    #[test]
    fn normalize_path_helpers_strip_query_and_add_leading_slash() {
        assert_eq!(
            normalize_request_path("/bucket/file.txt?download=1"),
            "/bucket/file.txt"
        );
        assert_eq!(normalize_path_prefix("bucket/private"), "/bucket/private");
        assert_eq!(normalize_path_prefix("/bucket/private"), "/bucket/private");
    }
}
