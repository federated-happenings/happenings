//! Players of SoundCloud and Spotify beside a name (ADR 0077). Only addresses are made here:
//! the browser loads a player once somebody presses play, and nothing before.

use url::Url;

/// Where one can hear somebody.
#[derive(Debug, Clone, PartialEq)]
pub struct Player {
    /// "SoundCloud"
    pub name: &'static str,
    /// Their page there, for a new tab.
    pub page: String,
    /// The provider's player, for a frame.
    pub frame: String,
}

/// What the play key beside a name opens: the first player, and the second to change to.
#[derive(Debug, Clone, PartialEq)]
pub struct Play {
    pub first: Player,
    pub second: Option<Player>,
}

impl Play {
    /// SoundCloud comes first: it plays whole tracks without an account more often.
    pub fn of<'a>(links: impl Iterator<Item = &'a str> + Clone) -> Option<Play> {
        let soundcloud = links.clone().find_map(soundcloud);
        let spotify = links.clone().find_map(spotify);
        let mut all = [soundcloud, spotify].into_iter().flatten();
        Some(Play {
            first: all.next()?,
            second: all.next(),
        })
    }
}

/// The parts of an address, if it is on this host.
fn path(link: &str, hosts: &[&str]) -> Option<Vec<String>> {
    let url = Url::parse(link).ok()?;
    let ours = matches!(url.scheme(), "http" | "https") && hosts.contains(&url.host_str()?);
    let parts = url.path_segments()?.filter(|p| !p.is_empty());
    ours.then(|| parts.map(str::to_owned).collect())
}

fn soundcloud(link: &str) -> Option<Player> {
    /// Pages of SoundCloud itself, where others have their name.
    const THEIRS: [&str; 12] = [
        "charts",
        "discover",
        "jobs",
        "pages",
        "player",
        "search",
        "signin",
        "stream",
        "terms-of-use",
        "upload",
        "you",
        "tags",
    ];
    let parts = path(
        link,
        &["soundcloud.com", "www.soundcloud.com", "m.soundcloud.com"],
    )?;
    // The profile, also from the address of one of its tabs or tracks.
    let who = parts.first()?;
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_".contains(c);
    if !who.chars().all(plain) || THEIRS.contains(&who.as_str()) {
        return None;
    }
    let page = format!("https://soundcloud.com/{who}");
    let mut frame = Url::parse("https://w.soundcloud.com/player/").ok()?;
    frame.query_pairs_mut().extend_pairs([
        ("url", page.as_str()),
        ("auto_play", "true"),
        ("show_comments", "false"),
        ("hide_related", "true"),
        ("show_reposts", "false"),
        // The title needs the room on a phone.
        ("show_artwork", "false"),
        ("show_playcount", "false"),
        ("buying", "false"),
        ("sharing", "false"),
        ("download", "false"),
    ]);
    Some(Player {
        name: "SoundCloud",
        page,
        frame: frame.into(),
    })
}

fn spotify(link: &str) -> Option<Player> {
    let parts = path(link, &["open.spotify.com"])?;
    // The reader's language may stand in front.
    let mut parts = parts.iter().filter(|p| !p.starts_with("intl-"));
    let (kind, id) = (parts.next()?, parts.next()?);
    let known = ["artist", "album", "track", "playlist"].contains(&kind.as_str());
    if !known || id.len() != 22 || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some(Player {
        name: "Spotify",
        page: format!("https://open.spotify.com/{kind}/{id}"),
        frame: format!("https://open.spotify.com/embed/{kind}/{id}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_profiles_we_can_play_get_a_key() {
        let play = |l: &str| Play::of(l.lines());
        let both = play("https://www.instagram.com/x\nhttps://open.spotify.com/intl-de/artist/4tZwfgrHOc3mvqYlEYSvVi?si=1\nhttps://m.soundcloud.com/dj_x/sets/one").unwrap();
        assert_eq!(both.first.page, "https://soundcloud.com/dj_x");
        assert!(both.first.frame.starts_with(
            "https://w.soundcloud.com/player/?url=https%3A%2F%2Fsoundcloud.com%2Fdj_x&auto_play=true"
        ));
        let second = both.second.unwrap();
        assert_eq!(
            second.frame,
            "https://open.spotify.com/embed/artist/4tZwfgrHOc3mvqYlEYSvVi"
        );
        for none in [
            "",
            "https://soundcloud.com/",
            "https://soundcloud.com/discover",
            "https://on.soundcloud.com/abc",
            "https://soundcloud.com.evil.example/x",
            "javascript:alert(1)//soundcloud.com/x",
            "https://open.spotify.com/user/somebody",
            "https://open.spotify.com/artist/short",
        ] {
            assert_eq!(play(none), None, "{none}");
        }
    }
}
