use crate::browser::ipc::{AdblockCosmeticRule, AdblockRedirectRule, AdblockScriptletRule};
use std::collections::HashSet;
use std::path::Path;

const BUNDLED_EASYLIST: &str = include_str!("../../engine/gecko/app/lists/easylist_core.txt");
const BUNDLED_ANTI_ADBLOCK: &str = include_str!("../../engine/gecko/app/lists/anti_adblock.txt");

#[derive(Debug, Clone)]
pub struct CompiledAdblockRules {
    pub block_domains: Vec<String>,
    pub allow_domains: Vec<String>,
    pub site_allow_domains: Vec<String>,
    pub url_substrings: Vec<String>,
    pub redirect_rules: Vec<AdblockRedirectRule>,
    pub scriptlet_rules: Vec<AdblockScriptletRule>,
    pub cosmetic_rules: Vec<AdblockCosmeticRule>,
}

/// Parses EasyList / uBlock Origin domain, network, `$redirect`, scriptlet, and cosmetic rules.
#[derive(Debug, Clone)]
pub struct AdblockEngine {
    block_domains: HashSet<String>,
    allow_domains: HashSet<String>,
    site_allow_domains: HashSet<String>,
    url_substrings: Vec<String>,
    redirect_rules: Vec<AdblockRedirectRule>,
    scriptlet_rules: Vec<AdblockScriptletRule>,
    cosmetic_rules: Vec<AdblockCosmeticRule>,
}

impl AdblockEngine {
    pub fn from_bundled_and_custom(custom_rules: &[String], extra_list_paths: &[&Path]) -> Self {
        let mut combined = String::from(BUNDLED_EASYLIST);
        combined.push('\n');
        combined.push_str(BUNDLED_ANTI_ADBLOCK);
        for path in extra_list_paths {
            if let Ok(content) = std::fs::read_to_string(path) {
                combined.push('\n');
                combined.push_str(&content);
            }
        }
        for rule in custom_rules {
            combined.push('\n');
            combined.push_str(rule);
        }
        Self::parse(&combined)
    }

    pub fn parse(raw: &str) -> Self {
        let mut block_set = HashSet::new();
        let mut allow_set = HashSet::new();
        let mut site_allow_set = HashSet::new();
        let mut substrings = Vec::new();
        let mut seen_sub = HashSet::new();
        let mut redirect_rules = Vec::new();
        let mut seen_redirects = HashSet::new();
        let mut scriptlet_rules = Vec::new();
        let mut cosmetic_rules = Vec::new();

        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty()
                || trimmed.starts_with('!')
                || trimmed.starts_with('[')
                || trimmed.contains("#@#")
            {
                continue;
            }

            if let Some(scriptlet) = parse_scriptlet_rule(trimmed) {
                scriptlet_rules.push(scriptlet);
                continue;
            }

            if let Some(cosmetic) = parse_cosmetic_rule(trimmed) {
                cosmetic_rules.push(cosmetic);
                continue;
            }

            if trimmed.starts_with('#') || trimmed.contains("##") {
                continue;
            }

            let (lhs, opts_str) = trimmed
                .split_once('$')
                .map_or((trimmed, ""), |(l, r)| (l.trim(), r.trim()));

            if let Some(rest) = lhs.strip_prefix("@@||") {
                if let Some(domain) = extract_domain_rule(rest) {
                    if has_document_option(opts_str) {
                        site_allow_set.insert(domain);
                    } else {
                        allow_set.insert(domain);
                    }
                }
                continue;
            }

            let (redirect_target, redirect_rule_only) = parse_redirect_option(opts_str);

            if let Some(rest) = lhs.strip_prefix("||")
                && let Some(domain) = extract_domain_rule(rest)
            {
                if !redirect_rule_only {
                    block_set.insert(domain.clone());
                }
                if let Some(target) = redirect_target
                    && seen_redirects.insert((domain.clone(), target.clone()))
                {
                    redirect_rules.push(AdblockRedirectRule {
                        pattern: domain,
                        target,
                    });
                }
                continue;
            }

            let stripped = lhs.strip_prefix("||").unwrap_or(lhs);
            let pattern = stripped
                .trim_matches('*')
                .trim_end_matches('^')
                .trim_matches('*')
                .to_ascii_lowercase();

            if let Some(target) = redirect_target
                && !pattern.is_empty()
                && seen_redirects.insert((pattern.clone(), target.clone()))
            {
                redirect_rules.push(AdblockRedirectRule {
                    pattern: pattern.clone(),
                    target,
                });
            }

            if !redirect_rule_only
                && pattern.len() >= 4
                && !pattern.contains('*')
                && !pattern.contains('^')
                && seen_sub.insert(pattern.clone())
            {
                substrings.push(pattern);
            }
        }

        // Longest patterns first so exact SDK path matches beat short generic ones.
        redirect_rules.sort_by_key(|a| std::cmp::Reverse(a.pattern.len()));

        Self {
            block_domains: block_set,
            allow_domains: allow_set,
            site_allow_domains: site_allow_set,
            url_substrings: substrings,
            redirect_rules,
            scriptlet_rules,
            cosmetic_rules,
        }
    }

    pub fn rule_count(&self) -> usize {
        self.block_domains.len()
            + self.allow_domains.len()
            + self.site_allow_domains.len()
            + self.url_substrings.len()
            + self.redirect_rules.len()
            + self.scriptlet_rules.len()
            + self.cosmetic_rules.len()
    }

    pub fn export_for_gecko(&self, site_exceptions: &[String]) -> CompiledAdblockRules {
        let mut block_domains: Vec<String> = self.block_domains.iter().cloned().collect();
        block_domains.sort();
        let mut allow_domains: Vec<String> = self.allow_domains.iter().cloned().collect();
        allow_domains.sort();
        let mut site_set = self.site_allow_domains.clone();
        for raw in site_exceptions {
            if let Some(host) = normalize_site_exception(raw) {
                site_set.insert(host);
            }
        }
        let mut site_allow_domains: Vec<String> = site_set.into_iter().collect();
        site_allow_domains.sort();
        CompiledAdblockRules {
            block_domains,
            allow_domains,
            site_allow_domains,
            url_substrings: self.url_substrings.clone(),
            redirect_rules: self.redirect_rules.clone(),
            scriptlet_rules: self.scriptlet_rules.clone(),
            cosmetic_rules: self.cosmetic_rules.clone(),
        }
    }
}

/// Normalizes a site hostname, URL, or `@@||host^$document` entry into a bare lowercase domain.
pub fn normalize_site_exception(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let cleaned = trimmed
        .strip_prefix("@@||")
        .unwrap_or(trimmed)
        .split('$')
        .next()
        .unwrap_or(trimmed)
        .trim_end_matches('^')
        .trim();
    let after_scheme = cleaned
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(cleaned);
    let authority = after_scheme.split(['/', '?', '#']).next()?.trim();
    let host = if let Some(rest) = authority.strip_prefix('[') {
        rest.split(']').next().unwrap_or(rest)
    } else {
        authority.split(':').next().unwrap_or(authority)
    };
    let normalized = host.trim_matches('.').to_ascii_lowercase();
    if normalized.is_empty() || normalized.contains(char::is_whitespace) {
        None
    } else {
        Some(normalized)
    }
}

/// Checks whether `host` or any parent domain matches an entry in `exceptions`.
pub fn host_in_exceptions(host: &str, exceptions: &[String]) -> bool {
    let Some(norm_host) = normalize_site_exception(host) else {
        return false;
    };
    if exceptions.is_empty() {
        return false;
    }
    let mut set = HashSet::with_capacity(exceptions.len());
    for raw in exceptions {
        if let Some(d) = normalize_site_exception(raw) {
            set.insert(d);
        }
    }
    let mut cur = norm_host;
    loop {
        if set.contains(&cur) {
            return true;
        }
        match cur.split_once('.') {
            Some((_, rest)) if !rest.is_empty() => cur = rest.to_owned(),
            _ => return false,
        }
    }
}

fn has_document_option(opts: &str) -> bool {
    opts.split(',').any(|opt| {
        let token = opt.trim().to_ascii_lowercase();
        matches!(token.as_str(), "document" | "doc" | "all")
    })
}

fn parse_redirect_option(opts: &str) -> (Option<String>, bool) {
    let mut target = None;
    let mut redirect_rule_only = false;
    for raw_opt in opts.split(',') {
        let opt = raw_opt.trim();
        let lower = opt.to_ascii_lowercase();
        if let Some(val) = lower.strip_prefix("redirect-rule=") {
            if !val.trim().is_empty() {
                target = Some(val.trim().to_owned());
                redirect_rule_only = true;
            }
        } else if let Some(val) = lower.strip_prefix("redirect=")
            && !val.trim().is_empty()
        {
            target = Some(val.trim().to_owned());
            redirect_rule_only = false;
        }
    }
    (target, redirect_rule_only)
}

fn parse_domain_list(domains_part: &str) -> (Vec<String>, Vec<String>) {
    let mut domains = Vec::new();
    let mut exclude_domains = Vec::new();
    for raw in domains_part.split(',') {
        let d = raw.trim().to_ascii_lowercase();
        if d.is_empty() || d == "*" {
            continue;
        }
        if let Some(neg) = d.strip_prefix('~') {
            if !neg.is_empty() {
                exclude_domains.push(neg.to_owned());
            }
        } else {
            domains.push(d);
        }
    }
    (domains, exclude_domains)
}

fn parse_scriptlet_rule(line: &str) -> Option<AdblockScriptletRule> {
    let (domains_part, rest) = line.split_once("##+js(")?;
    let body = rest.strip_suffix(')')?.trim();
    if body.is_empty() {
        return None;
    }
    let parts = split_scriptlet_args(body);
    let scriptlet = parts.first()?.trim().to_ascii_lowercase();
    if scriptlet.is_empty() {
        return None;
    }
    let args = parts.into_iter().skip(1).collect();
    let (domains, exclude_domains) = parse_domain_list(domains_part);
    Some(AdblockScriptletRule {
        domains,
        exclude_domains,
        scriptlet,
        args,
    })
}

fn split_scriptlet_args(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut escaped = false;
    let mut quote: Option<char> = None;
    for ch in body.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else {
                current.push(ch);
            }
            continue;
        }
        if ch == '\'' || ch == '"' {
            quote = Some(ch);
            continue;
        }
        if ch == ',' {
            out.push(current.trim().to_owned());
            current.clear();
            continue;
        }
        current.push(ch);
    }
    out.push(current.trim().to_owned());
    out
}

fn parse_cosmetic_rule(line: &str) -> Option<AdblockCosmeticRule> {
    if line.contains("##+js(") {
        return None;
    }
    let (domains_part, selector) = line.split_once("##")?;
    let selector = selector.trim();
    if selector.is_empty() || domains_part.trim().is_empty() {
        return None;
    }
    let (domains, exclude_domains) = parse_domain_list(domains_part);
    if domains.is_empty() {
        return None;
    }
    Some(AdblockCosmeticRule {
        domains,
        exclude_domains,
        selector: selector.to_owned(),
    })
}

#[cfg(test)]
impl AdblockEngine {
    pub fn matches_url(&self, url: &str) -> bool {
        let host = extract_host(url);
        if host_in_set(host, &self.allow_domains) {
            return false;
        }
        if host_in_set(host, &self.block_domains) {
            return true;
        }
        let lower = url.to_ascii_lowercase();
        self.url_substrings.iter().any(|s| lower.contains(s))
    }
}

fn extract_domain_rule(after_pipes: &str) -> Option<String> {
    let without_opts = after_pipes.split('$').next().unwrap_or(after_pipes);
    let candidate = without_opts
        .strip_suffix('^')
        .unwrap_or(without_opts)
        .trim();
    if candidate.is_empty()
        || candidate.contains('/')
        || candidate.contains('*')
        || !candidate.contains('.')
    {
        return None;
    }
    Some(candidate.to_ascii_lowercase())
}

#[cfg(test)]
fn extract_host(url: &str) -> &str {
    let after_scheme = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let host_port = after_scheme.split('/').next().unwrap_or(after_scheme);
    host_port.split(':').next().unwrap_or(host_port)
}

#[cfg(test)]
fn host_in_set(host: &str, set: &HashSet<String>) -> bool {
    if host.is_empty() || set.is_empty() {
        return false;
    }
    let mut cur = host.to_ascii_lowercase();
    loop {
        if set.contains(&cur) {
            return true;
        }
        match cur.split_once('.') {
            Some((_, rest)) if !rest.is_empty() => cur = rest.to_owned(),
            _ => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_easylist_blocks_subdomains_and_respects_exceptions() {
        let list = "\
[Adblock Plus 2.0]
! Comment line
||doubleclick.net^
||tracker.example.org^$third-party
@@||safe.tracker.example.org^
/pagead/js/
example.org##.ad-banner
";
        let engine = AdblockEngine::parse(list);
        assert!(engine.matches_url("https://ad.doubleclick.net/pixel"));
        assert!(engine.matches_url("https://tracker.example.org/collect"));
        assert!(!engine.matches_url("https://safe.tracker.example.org/ok.js"));
        assert!(engine.matches_url("https://cdn.site.com/pagead/js/ads.js"));
        assert!(!engine.matches_url("https://example.org/index.html"));
    }

    #[test]
    fn bundled_easylist_contains_real_block_rules() {
        let engine = AdblockEngine::from_bundled_and_custom(&[], &[]);
        assert!(engine.rule_count() > 50);
        assert!(
            engine.matches_url("https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js")
        );
        assert!(engine.matches_url("https://incoming.telemetry.mozilla.org/submit"));
        let compiled = engine.export_for_gecko(&[]);
        assert!(
            compiled
                .redirect_rules
                .iter()
                .any(|r| r.target == "adsbygoogle")
        );
        assert!(
            compiled
                .scriptlet_rules
                .iter()
                .any(|s| s.scriptlet == "set-constant")
        );
    }

    #[test]
    fn parses_redirects_scriptlets_cosmetic_and_site_exceptions() {
        let list = "\
||pagead2.googlesyndication.com/pagead/js/adsbygoogle.js$script,redirect=adsbygoogle
/blockadblock.$script,redirect-rule=blockadblock
@@||trusted.site.example^$document
modsite.example,~forum.modsite.example##+js(set-constant, canRunAds, true)
modsite.example##.adblock-overlay
";
        let engine = AdblockEngine::parse(list);
        assert!(!engine.matches_url("https://cdn.test.org/blockadblock.js"));
        assert!(
            engine.matches_url("https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js")
        );
        let compiled = engine.export_for_gecko(&["https://Docs.Example.Com:8443/guide".to_owned()]);
        assert!(
            compiled
                .site_allow_domains
                .contains(&"trusted.site.example".to_owned())
        );
        assert!(
            compiled
                .site_allow_domains
                .contains(&"docs.example.com".to_owned())
        );
        assert_eq!(compiled.redirect_rules.len(), 2);
        assert_eq!(compiled.scriptlet_rules.len(), 1);
        assert_eq!(compiled.scriptlet_rules[0].scriptlet, "set-constant");
        assert_eq!(
            compiled.scriptlet_rules[0].args,
            vec!["canRunAds".to_owned(), "true".to_owned()]
        );
        assert_eq!(compiled.cosmetic_rules.len(), 1);
        assert_eq!(compiled.cosmetic_rules[0].selector, ".adblock-overlay");
    }
}
