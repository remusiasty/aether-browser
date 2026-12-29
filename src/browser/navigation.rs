use crate::config::{
    BrowserSettings, CustomSearchAlias, resolve_custom_alias, resolve_navigation_input_with_aliases,
};
use crate::storage::{BookmarkRecord, HistoryEntry};

/// Normalize address bar navigation input with user-defined Omnisearch aliases.
pub fn prepare_navigation_url_with_aliases(
    raw: &str,
    settings: &BrowserSettings,
    custom_aliases: &[CustomSearchAlias],
) -> String {
    resolve_navigation_input_with_aliases(raw, settings, custom_aliases)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuggestionKind {
    Alias,
    Bookmark,
    History,
    PopularSite,
    Search,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OmniboxSuggestion {
    pub kind: SuggestionKind,
    pub title: String,
    pub subtitle: String,
    pub target_input: String,
    pub inline_completion: Option<String>,
    pub container_id: Option<u32>,
}

const POPULAR_DOMAINS: &[(&str, &str)] = &[
    ("youtube.com", "YouTube"),
    ("github.com", "GitHub"),
    ("reddit.com", "Reddit"),
    ("wikipedia.org", "Wikipedia"),
    ("google.com", "Google"),
    ("duckduckgo.com", "DuckDuckGo"),
    ("mail.proton.me", "Proton Mail"),
    ("gmail.com", "Gmail"),
    ("outlook.live.com", "Outlook"),
    ("addons.mozilla.org", "Mozilla Add-ons"),
    ("developer.mozilla.org", "MDN Web Docs"),
    ("mozilla.org", "Mozilla"),
    ("twitch.tv", "Twitch"),
    ("crates.io", "Crates.io"),
    ("docs.rs", "Docs.rs"),
    ("rust-lang.org", "Rust Programming Language"),
    ("stackoverflow.com", "Stack Overflow"),
    ("x.com", "X"),
    ("bsky.app", "Bluesky"),
    ("mastodon.social", "Mastodon"),
    ("discord.com", "Discord"),
    ("spotify.com", "Spotify"),
    ("soundcloud.com", "SoundCloud"),
    ("bandcamp.com", "Bandcamp"),
    ("netflix.com", "Netflix"),
    ("primevideo.com", "Prime Video"),
    ("notion.so", "Notion"),
    ("figma.com", "Figma"),
    ("linear.app", "Linear"),
    ("vercel.com", "Vercel"),
    ("cloudflare.com", "Cloudflare"),
    ("supabase.com", "Supabase"),
    ("hub.docker.com", "Docker Hub"),
    ("huggingface.co", "Hugging Face"),
    ("chatgpt.com", "ChatGPT"),
    ("claude.ai", "Claude"),
    ("perplexity.ai", "Perplexity"),
    ("amazon.com", "Amazon"),
    ("ebay.com", "eBay"),
    ("ikea.com", "IKEA"),
    ("store.steampowered.com", "Steam"),
    ("archive.org", "Internet Archive"),
    ("imdb.com", "IMDb"),
    ("letterboxd.com", "Letterboxd"),
    ("wiki.archlinux.org", "ArchWiki"),
    ("deepl.com", "DeepL Translator"),
    ("translate.google.com", "Google Translate"),
    ("maps.google.com", "Google Maps"),
    ("openstreetmap.org", "OpenStreetMap"),
    ("linkedin.com", "LinkedIn"),
    ("substack.com", "Substack"),
    ("medium.com", "Medium"),
    ("coursera.org", "Coursera"),
    ("khanacademy.org", "Khan Academy"),
    ("speedtest.net", "Speedtest"),
    ("fast.com", "Fast.com"),
];

/// Build ranked omnibox suggestions with customizable user Omnisearch aliases.
pub fn build_omnibox_suggestions_with_aliases(
    raw_query: &str,
    settings: &BrowserSettings,
    custom_aliases: &[CustomSearchAlias],
    bookmarks: &[BookmarkRecord],
    history: &[HistoryEntry],
    search_index_active: bool,
) -> Vec<OmniboxSuggestion> {
    let trimmed = raw_query.trim();
    let q = trimmed.to_ascii_lowercase();
    let mut out = Vec::new();

    if q.is_empty() {
        for bm in bookmarks.iter().take(3) {
            out.push(OmniboxSuggestion {
                kind: SuggestionKind::Bookmark,
                title: bm.title.clone(),
                subtitle: bm.url.clone(),
                target_input: bm.url.clone(),
                inline_completion: None,
                container_id: Some(bm.container_id),
            });
        }
        if search_index_active {
            for h in history.iter().take(4 - out.len().min(3)) {
                if !out.iter().any(|x| x.target_input == h.url) {
                    out.push(OmniboxSuggestion {
                        kind: SuggestionKind::History,
                        title: if h.title.is_empty() {
                            h.url.clone()
                        } else {
                            h.title.clone()
                        },
                        subtitle: h.url.clone(),
                        target_input: h.url.clone(),
                        inline_completion: None,
                        container_id: None,
                    });
                }
            }
        }
        return out;
    }

    if let Some((site_name, resolved)) = resolve_custom_alias(trimmed, custom_aliases) {
        out.push(OmniboxSuggestion {
            kind: SuggestionKind::Alias,
            title: format!("Search {site_name}"),
            subtitle: resolved.clone(),
            target_input: resolved,
            inline_completion: None,
            container_id: None,
        });
    } else {
        let resolved_direct =
            resolve_navigation_input_with_aliases(trimmed, settings, custom_aliases);
        let looks_like_url = trimmed.contains("://")
            || trimmed.starts_with("about:")
            || trimmed.starts_with("aether://")
            || (!q.contains(' ')
                && (q.starts_with("localhost")
                    || trimmed
                        .split('/')
                        .next()
                        .is_some_and(|h| h.contains('.') && !h.starts_with('.'))));
        out.push(OmniboxSuggestion {
            kind: if looks_like_url {
                SuggestionKind::PopularSite
            } else {
                SuggestionKind::Search
            },
            title: if looks_like_url {
                format!("Open {trimmed}")
            } else {
                format!("Search {} for \"{trimmed}\"", settings.search_engine_name)
            },
            subtitle: resolved_direct.clone(),
            target_input: if looks_like_url {
                resolved_direct
            } else {
                trimmed.to_owned()
            },
            inline_completion: None,
            container_id: None,
        });
    }

    if !q.contains(' ') && q.len() <= 8 {
        for spec in custom_aliases {
            let p_low = spec.prefix.to_ascii_lowercase();
            if p_low.starts_with(&q) && p_low != q {
                let comp = if p_low.ends_with('/') || p_low.ends_with(':') {
                    spec.prefix.clone()
                } else {
                    format!("{} ", spec.prefix)
                };
                out.push(OmniboxSuggestion {
                    kind: SuggestionKind::Alias,
                    title: format!("{}  ->  {}", spec.prefix, spec.name),
                    subtitle: if spec.example.is_empty() {
                        format!("{} <query>", spec.prefix)
                    } else {
                        spec.example.clone()
                    },
                    target_input: comp.clone(),
                    inline_completion: Some(comp),
                    container_id: None,
                });
                if out.len() >= 3 {
                    break;
                }
            }
        }
    }

    if settings.search_autocomplete_enabled {
        for bm in bookmarks {
            if bm.title.to_ascii_lowercase().contains(&q)
                || bm.url.to_ascii_lowercase().contains(&q)
            {
                out.push(OmniboxSuggestion {
                    kind: SuggestionKind::Bookmark,
                    title: bm.title.clone(),
                    subtitle: bm.url.clone(),
                    target_input: bm.url.clone(),
                    inline_completion: host_completion(&q, &bm.url),
                    container_id: Some(bm.container_id),
                });
            }
            if out.len() >= 6 {
                break;
            }
        }

        if search_index_active {
            for h in history {
                if out.iter().any(|x| x.target_input == h.url) {
                    continue;
                }
                if h.title.to_ascii_lowercase().contains(&q)
                    || h.url.to_ascii_lowercase().contains(&q)
                {
                    out.push(OmniboxSuggestion {
                        kind: SuggestionKind::History,
                        title: if h.title.is_empty() {
                            h.url.clone()
                        } else {
                            h.title.clone()
                        },
                        subtitle: h.url.clone(),
                        target_input: h.url.clone(),
                        inline_completion: host_completion(&q, &h.url),
                        container_id: None,
                    });
                }
                if out.len() >= 6 {
                    break;
                }
            }
        }

        if !q.contains(' ') {
            for (domain, name) in POPULAR_DOMAINS {
                let url = format!("https://{domain}/");
                if out.iter().any(|x| x.target_input.contains(domain)) {
                    continue;
                }
                if domain.starts_with(&q) || name.to_ascii_lowercase().starts_with(&q) {
                    let completion = domain.starts_with(&q).then(|| format!("{domain}/"));
                    out.push(OmniboxSuggestion {
                        kind: SuggestionKind::PopularSite,
                        title: format!("{name} ({domain})"),
                        subtitle: url.clone(),
                        target_input: url,
                        inline_completion: completion,
                        container_id: None,
                    });
                }
                if out.len() >= 7 {
                    break;
                }
            }
        }
    }

    out.truncate(7);
    out
}

fn host_completion(query_lower: &str, url: &str) -> Option<String> {
    if query_lower.contains(' ') || query_lower.is_empty() {
        return None;
    }
    let clean = url
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_start_matches("www.");
    if clean.to_ascii_lowercase().starts_with(query_lower) {
        Some(clean.split('/').next().unwrap_or(clean).to_owned())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::default_search_aliases;

    #[test]
    fn suggests_popular_sites_for_prefix_and_aliases() {
        let settings = BrowserSettings::default();
        let aliases = default_search_aliases();
        let you_hits =
            build_omnibox_suggestions_with_aliases("you", &settings, &aliases, &[], &[], true);
        assert_eq!(you_hits[0].kind, SuggestionKind::Search);
        assert!(
            you_hits
                .iter()
                .any(|s| s.target_input.contains("youtube.com"))
        );

        let wiki = build_omnibox_suggestions_with_aliases(
            "w/Quantum",
            &settings,
            &aliases,
            &[],
            &[],
            true,
        );
        assert_eq!(
            wiki[0].target_input,
            "https://en.wikipedia.org/wiki/Special:Search?search=Quantum"
        );
    }
}
