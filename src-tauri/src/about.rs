//! Where this build came from. CI stamps it in through environment variables at compile time:
//! a tagged release, a pull request's test build (its number, commit and CI run), or a build of main
//! (its commit and run). A build on a PC sets none of them and counts as a development build.

use crate::update::REPO;
use serde::Serialize;

#[derive(Serialize, Debug, PartialEq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Release,
    Pr,
    Main,
    Dev,
}

#[derive(Serialize, Debug, PartialEq, Clone)]
pub struct BuildInfo {
    pub version: &'static str,
    pub kind: Kind,
    pub pr: Option<u32>,
    /// full commit hash
    pub commit: Option<&'static str>,
    /// the CI run's number (counts up, so later builds have higher numbers) and its id (for its address)
    pub run: Option<u64>,
    pub run_id: Option<u64>,
}

impl BuildInfo {
    /// From the CI variables, any of which may be missing.
    fn from_env(
        version: &'static str,
        kind: Option<&'static str>,
        pr: Option<&'static str>,
        commit: Option<&'static str>,
        run: Option<&'static str>,
        run_id: Option<&'static str>,
    ) -> Self {
        fn num<T: std::str::FromStr>(s: Option<&str>) -> Option<T> {
            s.and_then(|s| s.parse().ok())
        }
        let commit = commit.filter(|c| c.len() >= 7 && c.chars().all(|ch| ch.is_ascii_hexdigit()));
        let kind = match kind {
            Some("release") => Kind::Release,
            Some("pr") if num::<u32>(pr).is_some() => Kind::Pr,
            Some("main") => Kind::Main,
            _ => Kind::Dev,
        };
        if kind == Kind::Dev {
            return BuildInfo { version, kind, pr: None, commit: None, run: None, run_id: None };
        }
        let pr = if kind == Kind::Pr { num(pr) } else { None };
        BuildInfo { version, kind, pr, commit, run: num(run), run_id: num(run_id) }
    }

    /// This build's.
    pub fn current() -> Self {
        Self::from_env(
            env!("CARGO_PKG_VERSION"),
            option_env!("RADCLIP_BUILD_KIND"),
            option_env!("RADCLIP_PR"),
            option_env!("RADCLIP_COMMIT"),
            option_env!("RADCLIP_RUN_NUMBER"),
            option_env!("RADCLIP_RUN_ID"),
        )
    }

    /// The label as text, the same as the page shows (dist/js/lib/build.js): "1.0.0",
    /// "1.0.0 · PR #5 · 8bbf3cc · build 4", "1.0.0 · main · 8bbf3cc · build 6" or "1.0.0 · dev".
    pub fn label(&self) -> String {
        let mut parts = vec![self.version.to_string()];
        match self.kind {
            Kind::Release => {}
            Kind::Dev => parts.push("dev".into()),
            Kind::Pr | Kind::Main => {
                parts.extend(self.pr.map(|n| format!("PR #{n}")));
                if self.kind == Kind::Main {
                    parts.push("main".into());
                }
                parts.extend(self.commit.map(|c| c[..7].to_string()));
                parts.extend(self.run.map(|r| format!("build {r}")));
            }
        }
        parts.join(" · ")
    }

    /// The GitHub page for one part of the build's label, if it has one.
    pub fn link(&self, part: &str) -> Option<String> {
        let base = format!("https://github.com/{REPO}");
        match part {
            "version" if self.kind == Kind::Release => Some(format!("{base}/releases/tag/v{}", self.version)),
            "pr" => self.pr.map(|n| format!("{base}/pull/{n}")),
            "commit" => self.commit.map(|c| format!("{base}/commit/{c}")),
            "run" => self.run_id.map(|id| format!("{base}/actions/runs/{id}")),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "0b84efa1234567890abcdef1234567890abcdef1";

    #[test]
    fn a_pr_build_keeps_its_details() {
        let b = BuildInfo::from_env("1.0.0", Some("pr"), Some("5"), Some(SHA), Some("42"), Some("4788876"));
        assert_eq!(b.kind, Kind::Pr);
        assert_eq!((b.pr, b.commit, b.run, b.run_id), (Some(5), Some(SHA), Some(42), Some(4_788_876)));
    }

    #[test]
    fn a_release_build() {
        let b = BuildInfo::from_env("1.2.0", Some("release"), None, Some(SHA), Some("50"), Some("1"));
        assert_eq!(b.kind, Kind::Release);
        assert_eq!(b.pr, None);
        assert_eq!(b.link("version").as_deref(), Some("https://github.com/Conrad33/radclip/releases/tag/v1.2.0"));
    }

    #[test]
    fn no_or_broken_variables_make_a_dev_build() {
        let dev = BuildInfo { version: "1.0.0", kind: Kind::Dev, pr: None, commit: None, run: None, run_id: None };
        assert_eq!(BuildInfo::from_env("1.0.0", None, None, None, None, None), dev);
        assert_eq!(BuildInfo::from_env("1.0.0", Some("pr"), Some("x"), Some(SHA), None, None), dev);
        assert_eq!(BuildInfo::from_env("1.0.0", Some("nightly"), Some("5"), None, None, None), dev);
    }

    #[test]
    fn a_commit_must_look_like_one() {
        let b = BuildInfo::from_env("1.0.0", Some("pr"), Some("5"), Some("../evil"), None, None);
        assert_eq!(b.commit, None);
        assert_eq!(b.link("commit"), None);
    }

    #[test]
    fn links_point_at_the_repo() {
        let b = BuildInfo::from_env("1.0.0", Some("pr"), Some("5"), Some(SHA), Some("42"), Some("4788876"));
        assert_eq!(b.link("pr").as_deref(), Some("https://github.com/Conrad33/radclip/pull/5"));
        assert_eq!(b.link("commit").as_deref(), Some(&*format!("https://github.com/Conrad33/radclip/commit/{SHA}")));
        assert_eq!(b.link("run").as_deref(), Some("https://github.com/Conrad33/radclip/actions/runs/4788876"));
        // a PR build's version isn't a release, and unknown parts have no page
        assert_eq!(b.link("version"), None);
        assert_eq!(b.link("elsewhere"), None);
    }

    #[test]
    fn a_main_build_has_no_pr() {
        let b = BuildInfo::from_env("1.0.0", Some("main"), Some("5"), Some(SHA), Some("6"), Some("1"));
        assert_eq!((b.kind, b.pr, b.commit, b.run), (Kind::Main, None, Some(SHA), Some(6)));
        assert_eq!(b.label(), "1.0.0 · main · 0b84efa · build 6");
        assert_eq!(b.link("commit").as_deref(), Some(&*format!("https://github.com/Conrad33/radclip/commit/{SHA}")));
        assert_eq!((b.link("pr"), b.link("version")), (None, None));
    }

    #[test]
    fn labels_match_the_page() {
        let pr = BuildInfo::from_env("1.0.0", Some("pr"), Some("5"), Some(SHA), Some("4"), Some("1"));
        assert_eq!(pr.label(), "1.0.0 · PR #5 · 0b84efa · build 4");
        assert_eq!(BuildInfo::from_env("1.2.0", Some("release"), None, None, None, None).label(), "1.2.0");
        assert_eq!(BuildInfo::from_env("1.0.0", None, None, None, None, None).label(), "1.0.0 · dev");
    }

    #[test]
    fn dev_builds_link_nowhere() {
        let b = BuildInfo::current();
        if b.kind == Kind::Dev {
            for part in ["version", "pr", "commit", "run"] {
                assert_eq!(b.link(part), None);
            }
        }
    }
}
