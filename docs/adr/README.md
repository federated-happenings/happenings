# Architecture decision records

| # | Decision | Status |
| --- | --- | --- |
| [0001](0001-record-architecture-decisions.md) | Record architecture decisions | accepted |
| [0002](0002-license-agpl.md) | License: AGPL-3.0-or-later | accepted |
| [0003](0003-rust-workspace.md) | Rust workspace with small crates | accepted |
| [0004](0004-sqlite-instance-postgres-index.md) | SQLite for instances, PostgreSQL for index nodes | accepted |
| [0005](0005-extractor-plugins-per-channel.md) | Extractor plugins per channel | accepted |
| [0006](0006-declarative-recipes-only.md) | Shared recipes are declarative only | accepted |
| [0007](0007-provenance-and-annotations.md) | Provenance for every fact, annotations instead of overwrites | accepted |
| [0008](0008-imip-invitations.md) | Calendar invitations via iMIP | accepted |
| [0009](0009-local-embeddings-for-learning.md) | Learning with local embeddings plus explainable features | accepted |
| [0010](0010-network-local-plus-open-indexes.md) | Network: local records plus open index nodes | accepted |
| [0011](0011-protocol-decided-in-phase-4.md) | Network protocol is decided in phase 4 | superseded by 0049 |
| [0012](0012-instagram-separate-opt-in-plugin.md) | Instagram as a separate, opt-in channel plugin | accepted |
| [0013](0013-english-project-language.md) | English as project language | accepted |
| [0014](0014-profiles-by-link.md) | Profiles by link instead of accounts | accepted |
| [0015](0015-server-rendered-components.md) | Server-rendered components with askama | accepted |
| [0016](0016-signed-records-before-protocol.md) | Signed records and a simple exchange before the protocol decision | accepted |
| [0017](0017-index-nodes-sqlite-push.md) | Index nodes: instances call, one SQLite file is enough | accepted |
| [0018](0018-guest-look-from-website.md) | A guest's look is read from their website | accepted |
| [0019](0019-agents-come-last-and-are-checked.md) | Agents come last, and what they say is checked | accepted |
| [0020](0020-app-and-shared-links.md) | Installed app, and links that everybody can open | accepted |
| [0021](0021-accounts-same-program.md) | Accounts for shared instances, in the same program | accepted |
| [0022](0022-lending-a-model.md) | Instances at home lend their language model | accepted |
| [0023](0023-plugins-as-webassembly.md) | Installed plugins are WebAssembly without a way out | accepted |
| [0024](0024-tours-bring-their-places.md) | Artists' websites are read as tours | accepted |
| [0025](0025-one-job-per-event.md) | One job per event finds out more | accepted |
| [0026](0026-artists-at-musicbrainz.md) | Artists are looked up once, at MusicBrainz | accepted |
| [0027](0027-events-by-hand.md) | People enter events themselves, for one, for all here, or for everybody | accepted |
| [0028](0028-pictures-become-text.md) | Pictures become text first | accepted |
| [0029](0029-people-say-how-to-read-a-source.md) | People say how to read a source | accepted |
| [0030](0030-sales-are-data.md) | Sales are data, and festivals are read again | accepted |
| [0031](0031-posters-of-our-own.md) | Posters are built from our own shapes | accepted |
| [0032](0032-pairs-are-compared.md) | Pairs that may be one event are compared, and every merger can be undone | accepted |
| [0033](0033-suggested-venues.md) | Suggested venues: programmes are compared, no model is asked | accepted |
| [0034](0034-artists-on-the-web.md) | The web says who artists are, and it has to prove it | accepted |
| [0035](0035-exhibitions-show-their-preview.md) | Exhibitions show the preview of their page | accepted |
| [0036](0036-a-city-is-enough.md) | An event may name only its city, and people choose how far to look | accepted |
| [0037](0037-below-the-title-when-nothing-is-offered.md) | Below the title, when a page offers nothing for links | accepted |
| [0038](0038-one-website-several-houses.md) | One website may speak for several houses | accepted |
| [0039](0039-one-field-for-every-link.md) | One field for every link | accepted |
| [0040](0040-recipes-come-first.md) | A recipe comes first and stands aside when it breaks | accepted |
| [0041](0041-a-model-proposes-recipes.md) | A model proposes a recipe, a run checks it, a person decides | accepted |
| [0042](0042-a-small-tree-of-genres.md) | A small tree of genres, written by hand | accepted |
| [0043](0043-venues-on-the-map.md) | Venues carry the ids of OpenStreetMap and Wikidata | accepted |
| [0044](0044-opening-hours-from-the-map.md) | Opening hours come from the map | accepted |
| [0045](0045-plugins-name-panels.md) | Plugins describe panels, the app counts and draws them | accepted |
| [0046](0046-similar-events.md) | Similar events are found in the app, and close is relative | accepted |
| [0047](0047-plugins-may-have-the-model-asked.md) | Plugins may have the language model asked, the app does the asking | accepted |
| [0048](0048-plugins-put-a-word-on-the-sheet.md) | Plugins put a word and a pictogram on the sheet | accepted |
| [0049](0049-activitypub-in-a-module.md) | ActivityPub, spoken by the index, in a module of its own | accepted |
| [0050](0050-friends.md) | Friends: two have to agree before a yes is seen | accepted |
| [0051](0051-circles.md) | Circles: private events with a few more eyes | accepted |
| [0052](0052-a-first-look.md) | Many venues: a first look for all, reading only on request | accepted |
| [0053](0053-what-people-and-places-are-known-for.md) | What artists and venues are known for grows with every evening | accepted |
| [0054](0054-following-a-series.md) | A series can be followed by its words | accepted |
| [0055](0055-genres-by-hand.md) | A person has the last word about genres | accepted |
| [0059](0059-the-door-counts-wrong-keys.md) | The door counts wrong keys | accepted |
| [0060](0060-notifications.md) | Notifications by Web Push | accepted |
| [0061](0061-how-many-go.md) | How many go: a number for everybody, names only for friends | accepted |
| [0062](0062-names-only-both-ways.md) | Names only between two who both share | accepted, changes 0050 and 0051 |
| [0063](0063-links-that-do-not-fit.md) | Links that do not fit are held before they do harm | accepted |
| [0064](0064-how-was-it.md) | How was it: one tap after an evening | accepted, extends 0009 |
| [0065](0065-the-model-decides-and-a-person-can-undo.md) | The model answers most questions, and a person can undo it | accepted, changed by 0069 |
| [0066](0066-each-house-its-own-mark.md) | Each house its own mark | accepted, extends 0038 |
| [0067](0067-only-exhibitions.md) | A museum can be read for its exhibitions alone | accepted, extends 0029 |
| [0068](0068-the-wall-is-what-you-follow.md) | The wall is what you follow | accepted, changes 0036 |
| [0069](0069-no-proof-is-not-no.md) | A missing proof is not a no, and a title says the house | accepted, changes 0065 |
| [0070](0070-names-from-the-events-own-page.md) | Names come from the event's own page, whatever kind it is | accepted, extends 0025, 0030 |
| [0071](0071-hard-jobs-go-to-an-agent.md) | Hard jobs go to an agent that runs already | accepted, extends 0019 |
| [0072](0072-who-plays-when-and-on-which-floor.md) | Who plays when, and on which floor | accepted, extends 0025, 0038, 0040, 0070 |
| [0073](0073-a-person-says-what-somebody-is-called.md) | A person says what somebody is called | accepted, extends 0034, 0039 |
| [0074](0074-links-of-venues-and-artists-are-alike.md) | Links of venues and artists are alike | accepted, extends 0024, 0039 |
| [0075](0075-nothing-on-is-no-error.md) | Nothing on is no error | accepted, extends 0019 |
| [0076](0076-little-known-artists.md) | Little-known artists are looked for where they are | accepted, changes 0034 |
| [0077](0077-listen-where-the-name-is.md) | Listen where the name is, and load nothing before | accepted, extends 0074 |

New ADR: copy the shape of an existing one, take the next number, open a pull request.
