use std::collections::HashSet;
use std::path::Path;

const BUNDLED_EASYLIST: &str = include_str!("../../engine/gecko/app/lists/easylist_core.txt");

#[derive(Debug, Clone)]
pub struct CompiledAdblockRules {
    pub block_domains: Vec<String>,
    pub allow_domains: Vec<String>,
    pub url_substrings: Vec<String>,
}

/// Parses EasyList / uBlock Origin domain & network filter syntax into fast runtime sets.
#[derive(Debug, Clone)]
pub struct AdblockEngine {
    block_domains: HashSet<String>,
    allow_domains: HashSet<String>,
    url_substrings: Vec<String>,
}

impl AdblockEngine {
    pub fn from_bundled_and_custom(custom_rules: &[String], extra_list_paths: &[&Path]) -> Self {
        let mut combined = String::from(BUNDLED_EASYLIST);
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
        let mut substrings = Vec::new();
        let mut seen_sub = HashSet::new();

        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty()
                || trimmed.starts_with('!')
                || trimmed.starts_with('[')
                || trimmed.starts_with('#')
                || trimmed.contains("##")
                || trimmed.contains("#@#")
            {
                continue;
            }

            if let Some(rest) = trimmed.strip_prefix("@@||") {
                if let Some(domain) = extract_domain_rule(rest) {
                    allow_set.insert(domain);
                }
                continue;
            }

            if let Some(rest) = trimmed.strip_prefix("||")
                && let Some(domain) = extract_domain_rule(rest)
            {
                block_set.insert(domain);
                continue;
            }

            // Strip any $options suffix for generic path/substring patterns.
            let core = trimmed.split('$').next().unwrap_or(trimmed).trim();
            let pattern = core.trim_matches('*');
            if pattern.len() >= 4
                && !pattern.contains('*')
                && !pattern.contains('^')
                && seen_sub.insert(pattern.to_ascii_lowercase())
            {
                substrings.push(pattern.to_ascii_lowercase());
            }
        }

        Self {
            block_domains: block_set,
            allow_domains: allow_set,
            url_substrings: substrings,
        }
    }

    pub fn rule_count(&self) -> usize {
        self.block_domains.len() + self.allow_domains.len() + self.url_substrings.len()
    }

    pub fn export_for_gecko(&self) -> CompiledAdblockRules {
        let mut block_domains: Vec<String> = self.block_domains.iter().cloned().collect();
        block_domains.sort();
        let mut allow_domains: Vec<String> = self.allow_domains.iter().cloned().collect();
        allow_domains.sort();
        CompiledAdblockRules {
            block_domains,
            allow_domains,
            url_substrings: self.url_substrings.clone(),
        }
    }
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
    }
}
