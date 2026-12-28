use super::*;

const SCALES: [(f32, &str); 2] = [(1.0, "100"), (1.5, "150")];
const DESKTOP: [Screen; 9] = [
    Screen::Discover,
    Screen::Search,
    Screen::Empty,
    Screen::Browse,
    Screen::Card,
    Screen::Settings,
    Screen::Updates,
    Screen::Replace,
    Screen::Intro,
];

pub(super) fn render(run: &mut Run) -> Result<(), String> {
    #[cfg(not(windows))]
    eprintln!("Rendering desktop views only. Setup requires Windows.");
    for (theme, shade) in [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")] {
        for locale in Locale::ALL {
            let variant = format!("{shade}-{}", locale.code());
            for (size, width) in [(chrome::SIZE, "normal"), (chrome::MIN_SIZE, "narrow")] {
                for screen in DESKTOP {
                    let mut app = run.app(locale, theme, size);
                    run.prepare(&mut app, screen)?;
                    for (scale, percent) in SCALES {
                        let name = format!("{}-{width}-{variant}-{percent}", screen.name());
                        run.capture(&app, screen.name(), &name, size, scale)?;
                    }
                }
            }
            #[cfg(windows)]
            for (scale, percent) in SCALES {
                run.setup_frame(locale, theme, &format!("setup-{variant}-{percent}"), scale)?;
            }
        }
    }
    Ok(())
}
