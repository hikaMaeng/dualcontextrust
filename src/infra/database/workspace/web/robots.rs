use std::time::Duration;

#[derive(Default)]
pub(super) struct Robots {
    rules: Vec<Rule>,
    pub delay: Duration,
}

struct Rule {
    allow: bool,
    pattern: String,
}

#[derive(Default)]
struct Group {
    agents: Vec<String>,
    rules: Vec<Rule>,
    delay: Option<Duration>,
}

impl Robots {
    pub(super) fn denied() -> Self {
        Self {
            rules: vec![Rule {
                allow: false,
                pattern: "/".into(),
            }],
            ..Self::default()
        }
    }

    pub(super) fn parse(text: &str) -> Self {
        let mut groups = Vec::<Group>::new();
        let mut collecting_agents = false;
        for raw in text.lines().take(12_000) {
            let line = raw.split('#').next().unwrap_or("").trim();
            let Some((field, value)) = line.split_once(':') else {
                continue;
            };
            let value = value.trim();
            let field = field.trim().to_ascii_lowercase();
            if field == "user-agent" {
                if !collecting_agents {
                    groups.push(Group::default());
                }
                if let Some(group) = groups.last_mut() {
                    group.agents.push(value.to_ascii_lowercase());
                }
                collecting_agents = true;
                continue;
            }
            collecting_agents = false;
            let Some(group) = groups.last_mut() else {
                continue;
            };
            match field.as_str() {
                "allow" | "disallow" if !value.is_empty() && group.rules.len() < 200 => {
                    let allow = field == "allow";
                    if value.chars().count() <= 256 {
                        group.rules.push(Rule {
                            allow,
                            pattern: value.into(),
                        });
                    } else if !allow {
                        let pattern = value
                            .chars()
                            .take(256)
                            .collect::<String>()
                            .trim_end_matches('$')
                            .to_owned();
                        group.rules.push(Rule { allow, pattern });
                    }
                }
                "crawl-delay" => {
                    group.delay = value
                        .parse::<f64>()
                        .ok()
                        .filter(|sec| sec.is_finite() && *sec >= 0.0)
                        .map(|sec| Duration::from_secs_f64(sec.min(600.0)));
                }
                _ => {}
            }
        }
        let owns = groups
            .iter()
            .any(|group| group.agents.iter().any(|agent| agent == "dualcontext"));
        let token = if owns { "dualcontext" } else { "*" };
        let mut chosen = groups
            .into_iter()
            .filter(|group| group.agents.iter().any(|agent| agent == token))
            .collect::<Vec<_>>();
        let delay = chosen
            .iter()
            .find_map(|group| group.delay)
            .unwrap_or_default();
        let rules = chosen
            .iter_mut()
            .flat_map(|group| std::mem::take(&mut group.rules))
            .take(200)
            .collect();
        Self { rules, delay }
    }

    pub(super) fn allows(&self, path: &str) -> bool {
        let bounded = path.chars().take(2048).collect::<String>();
        self.rules
            .iter()
            .filter(|rule| matches(&rule.pattern, &bounded))
            .max_by_key(|rule| (rule.pattern.len(), rule.allow))
            .is_none_or(|rule| rule.allow)
    }
}

fn matches(pattern: &str, path: &str) -> bool {
    let anchored = pattern.ends_with('$');
    let pattern = pattern.strip_suffix('$').unwrap_or(pattern);
    let pieces = pattern.split('*').collect::<Vec<_>>();
    let Some(rest) = path.strip_prefix(pieces[0]) else {
        return false;
    };
    if pieces.len() == 1 {
        return !anchored || rest.is_empty();
    }
    let mut remaining = rest;
    let (tail, middle) = pieces[1..]
        .split_last()
        .expect("wildcard has a trailing part");
    for &piece in middle {
        let Some((_, suffix)) = remaining.split_once(piece) else {
            return false;
        };
        remaining = suffix;
    }
    if anchored {
        remaining.ends_with(*tail)
    } else {
        remaining.contains(*tail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefer_explicit_agent_longest_path_and_allow_on_tie() {
        let robots = Robots::parse("User-agent: *\nDisallow: /\n\nUser-agent: dualcontext\nDisallow: /dir\nAllow: /dir/open\nDisallow: /*.pdf$\nAllow: /dir/open\nDisallow: /dir/open\nCrawl-delay: 1.25\nSitemap: https://example.org/maps.xml");
        assert!(robots.allows("/"));
        assert!(!robots.allows("/dir/private"));
        assert!(robots.allows("/dir/open"));
        assert!(!robots.allows("/one/a.pdf"));
        assert!(robots.allows("/one/a.pdf?format=html"));
        assert_eq!(robots.delay, Duration::from_millis(1250));
    }
}
