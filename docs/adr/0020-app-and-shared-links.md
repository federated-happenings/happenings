# 20. Installed app, and links that everybody can open

- Status: accepted
- Date: 2026-12-26

## Context

People want Happenings on their home screen and in the dock, and they want to send events to friends. An instance is private: its address leads others to a login, and many instances are not reachable from outside at all.

## Decision

**Web app, no stores.** Manifest, icons and service worker make Happenings installable on iOS, Android, macOS, Windows and Linux. One script (`scripts/icons.py`) draws all icons from the mark: full squares for Apple, which cuts its own corners; a maskable version with room at the edge for Android and Chrome on the Mac; a finished tile for Windows and Linux; a one-colour shape for tinted Android icons.

**Offline.** Pages come from the network first. The last 60 pages somebody opened (wall, own dates, events, places) are kept on the device for later. Pages with keys or personal links are never kept, and another person signing in clears the copies.

**Start address.** iPhones give an app on the home screen no cookies of the browser. The manifest is therefore made for the person who asks, and its start address carries a key derived from their secret. It opens the profile like the personal link does.

**Sharing leads to the index.** A shared event links to its page on the index (`/i/<key>/e/<id>`), which anybody can open: poster colours, facts, calendar entry, and a preview picture. If we have not delivered the event but a followed instance behind an index has, its page there is used. Otherwise the link is the venue's website. The instance's own address is never shared.

**Pictures.** `happenings-poster` draws an event as PNG in two formats, 1200 × 630 for previews and 1080 × 1920 for stories, with our fonts and the guest's look, without a browser. The index draws previews on demand and keeps the last 200.

## Consequences

Installing needs HTTPS or localhost; browsers do not allow it on plain addresses in the home network. Shared pages live as long as the event is upcoming and shared, and search engines are asked to leave them alone. Whoever gets a link sees which instance read the event, but nothing about the person who shared it.

Marks are not on the pictures yet, because they are not part of the network (ADR 0018). Notifications are a later step.
