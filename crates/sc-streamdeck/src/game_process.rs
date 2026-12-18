//! Turns the app's launch and exit notices for the game's exe into edges.

pub const GAME_EXES: &[&str] = &["StarCitizen.exe", "StarCitizenDev.exe"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Launched,
    Exited,
}

#[derive(Debug, Default)]
pub struct GameProcess {
    running: Option<bool>,
}

#[must_use]
pub fn is_game(application: &str) -> bool {
    GAME_EXES
        .iter()
        .any(|exe| exe.eq_ignore_ascii_case(application))
        // Linux truncates `/proc/<pid>/comm` to 15 bytes, which cuts `StarCitizenDev.exe` here.
        || application.eq_ignore_ascii_case("StarCitizenDev.")
}

impl GameProcess {
    pub fn launched(&mut self, application: &str) -> Option<Edge> {
        if !is_game(application) {
            return None;
        }
        let was_running = self.running.replace(true);
        (was_running != Some(true)).then_some(Edge::Launched)
    }

    pub fn terminated(&mut self, application: &str) -> Option<Edge> {
        if !is_game(application) {
            return None;
        }
        let was_running = self.running.replace(false);
        (was_running == Some(true)).then_some(Edge::Exited)
    }

    #[must_use]
    pub fn is_running(&self) -> bool {
        self.running == Some(true)
    }

    /// Whether the game is known not to run; `false` before any notice.
    #[must_use]
    pub fn has_exited(&self) -> bool {
        self.running == Some(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_launch_is_one_edge() {
        let mut watch = GameProcess::default();
        assert_eq!(watch.launched("StarCitizen.exe"), Some(Edge::Launched));
        assert!(watch.is_running());
    }

    #[test]
    fn a_second_launch_without_exit_is_ignored() {
        let mut watch = GameProcess::default();
        watch.launched("StarCitizen.exe");
        assert_eq!(watch.launched("StarCitizen.exe"), None);
    }

    #[test]
    fn exit_after_launch_is_one_edge() {
        let mut watch = GameProcess::default();
        watch.launched("StarCitizen.exe");
        assert_eq!(watch.terminated("StarCitizen.exe"), Some(Edge::Exited));
        assert!(!watch.is_running());
        assert!(watch.has_exited());
        assert_eq!(watch.terminated("StarCitizen.exe"), None);
    }

    #[test]
    fn nothing_is_known_before_the_first_notice() {
        assert!(!GameProcess::default().has_exited());
    }

    #[test]
    fn exit_without_launch_is_no_edge() {
        let mut watch = GameProcess::default();
        assert_eq!(watch.terminated("StarCitizen.exe"), None);
        assert!(!watch.is_running());
        assert_eq!(watch.launched("StarCitizen.exe"), Some(Edge::Launched));
    }

    #[test]
    fn other_applications_are_ignored() {
        let mut watch = GameProcess::default();
        assert_eq!(watch.launched("notepad.exe"), None);
        assert!(!watch.is_running());
        watch.launched("StarCitizen.exe");
        assert_eq!(watch.terminated("notepad.exe"), None);
        assert!(watch.is_running());
    }

    #[test]
    fn the_exe_name_matches_without_regard_to_case() {
        let mut watch = GameProcess::default();
        assert_eq!(watch.launched("starcitizen.EXE"), Some(Edge::Launched));
        assert!(is_game("STARCITIZEN.EXE"));
    }

    #[test]
    fn the_dev_client_counts_as_the_game() {
        let mut watch = GameProcess::default();
        assert_eq!(watch.launched("StarCitizenDev.exe"), Some(Edge::Launched));
        assert_eq!(watch.terminated("StarCitizenDev.exe"), Some(Edge::Exited));
    }

    #[test]
    fn the_truncated_linux_comm_name_counts_as_the_dev_client() {
        assert!(is_game("StarCitizenDev."));
        let mut watch = GameProcess::default();
        assert_eq!(watch.launched("StarCitizenDev."), Some(Edge::Launched));
        assert_eq!(watch.terminated("StarCitizenDev."), Some(Edge::Exited));
        assert!(!is_game("StarCitizen."));
        assert!(!is_game("StarCitizenDev"));
    }
}
