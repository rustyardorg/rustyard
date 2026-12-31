use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Point {
    UpdatesItself,
    AdministratorRights,
    StartsWithComputer,
    GoesOnline,
    ReadsOtherApps,
    ReadyMadeParts,
    DefenderWarning,
}

impl Point {
    pub const ALL: [Point; 7] = [
        Point::UpdatesItself,
        Point::AdministratorRights,
        Point::StartsWithComputer,
        Point::GoesOnline,
        Point::ReadsOtherApps,
        Point::ReadyMadeParts,
        Point::DefenderWarning,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Point::UpdatesItself => "updates-itself",
            Point::AdministratorRights => "administrator-rights",
            Point::StartsWithComputer => "starts-with-computer",
            Point::GoesOnline => "goes-online",
            Point::ReadsOtherApps => "reads-other-apps",
            Point::ReadyMadeParts => "ready-made-parts",
            Point::DefenderWarning => "defender-warning",
        }
    }

    pub fn sentence(self) -> &'static str {
        match self {
            Point::UpdatesItself => "Downloads and installs its own updates.",
            Point::AdministratorRights => "Uses administrator rights for some of what it does.",
            Point::StartsWithComputer => "Starts with the computer unless you turn that off.",
            Point::GoesOnline => "Goes online by itself for more than its main job, such as to send usage data.",
            Point::ReadsOtherApps => "Can record the screen, camera, microphone or what you type in other apps.",
            Point::ReadyMadeParts => "Includes ready-made parts that are not built from its source.",
            Point::DefenderWarning => "Microsoft Defender may block or delete its files. That can be a false alarm.",
        }
    }
}

/// The points of one app, and the release the source review found them in.
/// Without a release they are from the app's file in the registry. No points
/// means that there is nothing to say.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoodToKnow {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, deserialize_with = "crate::features::lenient")]
    pub points: Vec<Point>,
}

impl GoodToKnow {
    pub fn new(version: Option<&str>, points: &[Point]) -> GoodToKnow {
        let mut points = points.to_vec();
        points.sort_unstable();
        points.dedup();
        GoodToKnow {
            version: version.map(str::to_string),
            points,
        }
    }

    pub fn from(&self) -> String {
        match &self.version {
            Some(v) => format!(
                "From our review of {}. Other versions can differ.",
                crate::version::display(v)
            ),
            None => "From the app's file in Rustyard's registry.".to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_is_written_as_its_id() {
        for p in Point::ALL {
            assert_eq!(serde_json::to_value(p).unwrap(), p.id());
        }
    }

    #[test]
    fn a_point_a_newer_registry_added_is_left_out() {
        let read: GoodToKnow =
            serde_json::from_str(r#"{"version":"v1","points":["updates-itself","reads-minds"]}"#).unwrap();
        assert_eq!(read, GoodToKnow::new(Some("v1"), &[Point::UpdatesItself]));
    }

    #[test]
    fn each_point_is_said_once_in_the_order_of_the_list() {
        let g = GoodToKnow::new(None, &[Point::GoesOnline, Point::UpdatesItself, Point::GoesOnline]);
        assert_eq!(g.points, [Point::UpdatesItself, Point::GoesOnline]);
        assert_eq!(g.from(), "From the app's file in Rustyard's registry.");
    }
}
