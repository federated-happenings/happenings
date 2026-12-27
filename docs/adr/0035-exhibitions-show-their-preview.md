# 35. Exhibitions show the preview of their page

- Status: accepted
- Date: 2026-12-27
- Changes: for exhibitions only, that pictures are never taken over ([ADR 0018](0018-guest-look-from-website.md)) or stored ([ADR 0028](0028-pictures-become-text.md))

## Context

Whether an exhibition is worth the way is said best by a picture, then by a few sentences. Without them people cannot even say that it is not for them. Our own shapes (ADR 0031) say little about somebody else's paintings, and sentences need a language model that may be away. Museums already choose one picture and one summary of each exhibition for links to it, the `og:image` and `og:description` that messengers show.

## Decision

**Only what is offered for links.** For an exhibition with a page of its own we take the preview picture and the summary, or the paragraphs that begin with that summary if they say more. No other picture of the page is taken. No model is asked.

**The website decides.** robots.txt and reservations for text and data mining count for the page and for the picture, and so do `noimageindex` and `max-image-preview:none`. Logos are left out, and so is what a house shows for several exhibitions alike.

**Small, with its source, only here.** The picture is written anew without metadata, at most 1000 pixels long, and lies in the database. It is served to people who are signed in, always with a link to the page. It never reaches another instance, an index, a shared link or a picture we draw. Browsers of our people do not contact the museum.

**The sheet takes its colour.** The colour that leads in the picture dyes the sheet of the exhibition, unless a person or its poster (ADR 0031) says otherwise. It is found by arithmetic. A colour is no picture, so it may also be on a picture we draw to share.

**It goes when it goes there.** Each page is looked at again after two weeks. A picture that is no longer offered is deleted, and so is one whose exhibition is tidied away.

**Whoever runs the instance can switch it off** under *Betreiben*. Then all of them are deleted.

**Whose work it shows** is asked of the model with the other details of the page (ADR 0025), because programmes seldom say it.

## Consequences

Offering a picture for links is not a licence. Whoever runs an instance for many people should ask the museums, or switch pictures off. Each exhibition costs one more visit of its page every two weeks. Events other than exhibitions keep our own posters.
