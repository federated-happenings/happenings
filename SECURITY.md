# Security

## Security model

- **No code from other instances.** What peers, indexes and shared recipes send is data. A feature that runs any of it is a security bug.
- **Plugins have no way out.** Installed plugins are WebAssembly without imports: no network, no files, nothing about people, limited memory and work. Only an admin installs or updates them, and a file from the directory has to have the listed SHA-256 (ADR 0023).
- **Plugin manifests are enforced.** A plugin can only read and write what its manifest declares and the instance approved.
- **Private data stays private.** Circle and private events, RSVPs within circles, and images (flyers, story screenshots) never reach an index node.
- **Secrets live in `.env`.** API keys, mailbox credentials and tokens are never stored in the database or in recipes, and never logged.
- **Public instances need an admin token.** Without `HAPPENINGS_ADMIN_TOKEN` everyone who reaches the address is the owner. With it, nobody sees anything without the token or a personal link.
- **The database cannot sign anybody in.** Devices and links from mails are stored as digests only. Passkeys are checked for this address, with user verification, and every question is good for one answer.
- **Personal links are the exception.** They are kept as they are, because admins have to be able to copy them. They end when their person has a passkey or a confirmed address.
- **Mails go where they were asked for.** Links are good for 15 minutes and one use, limited per address, and carry no text by strangers. Members of shared instances can send calendar invitations only to their own confirmed address.
- **The installed app has a key, too.** Its start address opens the profile. It is only in the manifest of a person who is signed in.
- **Sharing never shows your address.** Shared links lead to the index or to the venue.
- **Personal links are keys.** Whoever has a person's link is that person (ADR 0014). Feed addresses carry a separate key that only opens feeds.
- **The instance does not look around in your network.** Addresses to read are resolved and checked, also after redirects; private ranges need `HAPPENINGS_ALLOW_PRIVATE_ADDRESSES=true`.
- **Peers are strangers with a key.** Records from other instances must be signed by the followed peer, are cut to size and validated like web content, and cannot change what we read ourselves. The key is pinned at first contact.
- **An index can hide, not lie.** Its addresses contain the author's key and every record is checked. New instances wait for the operator; deliveries are limited in size and number.
- **Logos are redrawn.** Pictures from websites are decoded within limits, turned into one-colour masks by us, and SVG cannot load anything.
- **The instance's own key is in the database.** It is drawn there on first use. Whoever has a backup can speak as this instance. The copies made before updates lie beside the database, with the same file permissions.
- **Agents have a key of their own.** It opens venues and public events, nothing about people. The door is closed until the owner opens it.
- **Pages cannot steer the built-in agent.** The model can only name events that are printed on the page and links on the same site.
- **A lent model answers one question only.** Others name an address, the question is ours, and the limit is yours. Private addresses are refused.
- **Helpers are not believed.** What they found is checked against the page, and only instances you accepted may answer.
- **Foreign content is text.** Titles, descriptions and colours from the web are escaped or validated; only `http(s)` links are kept; scripts run only from the instance itself (CSP).

## Reporting a vulnerability

Please do not open a public issue for security problems. Use GitHub's private vulnerability reporting for this repository (Security tab → Report a vulnerability). You will get an answer as soon as possible.
