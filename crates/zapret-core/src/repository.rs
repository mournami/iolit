//! Public distribution endpoints. Keep the channel names stable for older clients.
macro_rules! url {
    ($host:literal, $path:literal) => {
        concat!("https://", $host, "/iolitapp/iolit", $path)
    };
}

pub const HOME: &str = url!("github.com", "");
pub const APP: [&str; 2] = [
    url!("github.com", "/releases/download/app/"),
    url!("raw.githubusercontent.com", "/mirror-app/"),
];
pub const BUNDLES: [&str; 3] = [
    url!("github.com", "/releases/download/bundle2/"),
    url!("raw.githubusercontent.com", "/mirror-bundle2/"),
    url!("cdn.jsdelivr.net/gh", "@mirror-bundle2/"),
];
pub const ROUTER: &str = url!("github.com", "/releases/download/router/");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_download_routes() {
        let repo = "iolitapp/iolit";
        assert_eq!(HOME, format!("https://github.com/{repo}"));
        assert_eq!(APP[0], format!("{HOME}/releases/download/app/"));
        assert_eq!(BUNDLES[0], format!("{HOME}/releases/download/bundle2/"));
        assert_eq!(ROUTER, format!("{HOME}/releases/download/router/"));
        let raw = format!("https://raw.githubusercontent.com/{repo}");
        assert_eq!(APP[1], format!("{raw}/mirror-app/"));
        assert_eq!(BUNDLES[1], format!("{raw}/mirror-bundle2/"));
        assert_eq!(
            BUNDLES[2],
            format!("https://cdn.jsdelivr.net/gh/{repo}@mirror-bundle2/")
        );
    }
}
