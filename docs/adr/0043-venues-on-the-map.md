# 43. Venues carry the ids of OpenStreetMap and Wikidata

- Status: accepted
- Date: 2026-12-28
- Adds to: [ADR 0016](0016-signed-records-before-protocol.md), [ADR 0024](0024-tours-bring-their-places.md), [ADR 0033](0033-suggested-venues.md)

## Context

"LOCH", "Loch Wuppertal" and "LOCH e. V." are one house. A tour, a peer and a person each bring their own spelling, and names alike enough for a computer may be two houses, while one house may have names that share no word. Artists have an identity at MusicBrainz (ADR 0026). Venues had only name and position.

## Decision

- A venue keeps `osm_id` (`way/123`) and `wikidata_id` (`Q42`), which the map names along with it. They are looked for together with address and country, by the same service, and again after a month if nothing was found.
- An entry counts if its name is like the venue's, it is within 300 metres of the address (or in the same city, if there is no address), and it is a house rather than a street, a stop, a car park or a town.
- An entry whose name has all words of the venue's ("K20 - Kunstsammlung NRW" for "K20", the city left out) counts if it is a place for culture and one more thing agrees: it is within 300 metres of the address, or it has the same website. If two different ones fit, neither counts. A number in the name of the entry that ours lacks tells houses apart: "K20" is not all of "Kunstsammlung NRW".
- If no name fits, the map is asked for the address. A place for culture there counts if it has the same website, whatever its name, unless a number in it says that it is one of several houses.
- A venue with several houses has no entry itself, its houses have. It loses its entry with the first house.
- The ids are used where one house could become two: when a tour or an organiser names a hall, when a peer tells of a venue, when venues are suggested, and when events are compared (ADR 0032).
- Two venues with one id are not made one by themselves. Whoever curates sees a note on the page of each.
- A new name or address drops the ids, and they are looked for again.
- Records of venues carry them as `osm` and `wikidata`, both optional. They are references, not data of the map; nothing else from there goes into records because of them.

## Consequences

- Small places are often missing on the map. They stay as they were, known by name and position.
- Ids at OpenStreetMap may change when somebody redraws a house. Then one house may be there twice again, never two as one.
- A peer that claims a wrong id can have its events shown at one of our venues, as it could before by using the name.
- Older instances ignore the new fields.
