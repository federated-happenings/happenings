# 77. Listen where the name is

- Status: accepted
- Date: 2026-12-31
- Extends: [ADR 0074](0074-links-of-venues-and-artists-are-alike.md)

## Context

Whoever reads a line-up wants to know what the names sound like. Until now that meant leaving for SoundCloud or Spotify, once per name. Both offer players for other pages. But whatever is loaded from there tells the provider who looks at what, and our pages load nothing from others.

## Decision

**A key beside the name opens the provider's own player on the page of the event**, one at a time, at the lower edge. It is there for everybody with an address at SoundCloud or Spotify: entered by hand, from MusicBrainz, or proved on the web, but never one a person took away. With both, SoundCloud comes first and the other is one tap away.

**Nothing is loaded before somebody presses the key.** The page holds only the address. The frame gets no referrer, so the provider does not learn which event it was. The page about data says what the provider sees from then on.

**A frame, never a script.** The content security policy allows frames of `w.soundcloud.com` and `open.spotify.com` and nothing else of them. Spotify's player starts by a message that its own script for other pages sends, too; if they change it, a second tap in the player does it. The address of a player is built from the checked name or id, never copied.

**Without a script the key is a link** to their page there.

## Consequences

What one hears is up to the provider. Without an account Spotify plays short previews, and tracks of SoundCloud Go are previews in every frame. Some phones want a second tap in the player before there is sound. Leaving the page ends the music.

Bandcamp's player needs the number of an album, which its address does not say, so it has no key. Neither have short links (`on.soundcloud.com`).
