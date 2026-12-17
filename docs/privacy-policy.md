# Felrax privacy policy

Last updated 16 December 2026.

This policy covers the Felrax Android, Windows, Linux and browser apps, the felrax.app website and the public relay at public.felrax.app. Independent servers and integrations have their own operators and privacy practices.

## Who operates Felrax

[Somepub](https://github.com/Somepub) operates the website and public relay. For privacy questions or requests, email [info@felrax.app](mailto:info@felrax.app).

The public relay is off by default. A new profile lists public.felrax.app but does not connect to it. If you enable it, Felrax saves that choice and can reconnect on later launches. You can disable it in the server list. Online maps can still contact tile providers independently.

Felrax does not require a Felrax account, email address, or password. The app creates a device identity and lets the user choose a callsign.

## Information kept on the device

The app stores settings and working data needed to run Felrax. Depending on the features used, this can include the callsign, device keys and identifier, group names and membership, group keys, map objects, cached message history, location and track history, map settings, and imported offline map files.

Storage is platform-specific. Native profile data is protected using platform facilities where supported. Browser data is stored per site origin in browser storage; clearing the browser's Felrax site data removes it. Map archives and other local caches can use separate storage from the profile.

Felrax disables Android backup and asks Android to exclude app data from cloud backups and device transfers. Do not rely on a phone backup to recover your profile or group keys. Files you export separately may be backed up by other apps.

## Information shared through Felrax groups

When the user enables location sharing and grants location permission, Felrax reads device location and can send position reports to the selected groups. Location may continue to be read while the app is in the background when the user has enabled sharing and Android permits the location foreground service to run. The user can turn location sharing off in the app and revoke operating-system permission.

The user may also send map objects, messages, group events, and camera-stream signaling to selected groups. Camera video is sent to the selected viewers using the chosen media transport.

The default **Static Group Key** protocol encrypts Felrax group payloads on the sending device. If you use a relay, it stores and forwards encrypted envelopes without the group key needed to read those payloads. Group members who hold the key can read the group content. Removing a member does not erase copies already received or guarantee that a previously distributed key has been erased from that device.

The optional **Transport-only** feature is off by default. When used, Felrax sends group content without application encryption. The server or transport operator may be able to read it.

When you connect to a relay, it processes routing and delivery information needed to operate, including group identifiers, a stable sender device identifier, envelope arrival time, and envelope size. The hosting network can also observe the connecting IP address. These values do not contain the plaintext map object or message body in Static Group Key mode, but stable identifiers and activity metadata can still be sensitive.

## Optional public relay storage and retention

If you use the public relay, it stores messages for delivery and history. The default configuration removes ordinary history older than 30 days during periodic cleanup. Older messages may be removed sooner if history exceeds 1,000,000 messages or 1 GiB across the relay. The operator can change these limits.

When a group registers an access token, the relay stores the group identifier and token to control future subscriptions. This token is separate from the encryption key. These records have no automatic expiry and can remain after messages are deleted. Contact us to request removal.

The relay logs connection and disconnection events with a temporary connection number, along with errors and service diagnostics. The standard reverse proxy configuration does not enable per-request access logs. The hosting network processes IP addresses to establish connections. Message history limits do not govern operational logs or infrastructure backups.

If the user connects to a self-hosted Felrax server, that server's administrator controls its storage, logs, retention settings, and access. Felrax cannot apply the public relay's retention settings to an independently operated server.

## Other connections and service providers

The default online map uses OpenStreetMap. Other built-in sources include OpenFreeMap and NASA Global Imagery Browse Services. A hybrid map can contact more than one provider. Providers receive your IP address and requests identifying the area and zoom level you view. This can reveal your approximate location when the map follows you, even if group location sharing is off. Using only local map files avoids online tile requests.

When you visit felrax.app, the web server receives your IP address and browser request details to serve the page. The homepage loads icons from Simple Icons and jsDelivr and store badges from Google Play, Microsoft and Flathub. Your browser sends these providers your IP address and request details. Hosting and network providers also process connection data to deliver the site and relay traffic.

Native clients can connect to user-configured TAK servers, gateways, plugins, and other Felrax servers. Information sent to those destinations is available to their operators according to the selected protocol and configuration. A plain TCP connection does not provide application-level Felrax encryption. Check the destination's security and privacy practices before sending information.

Felrax does not include advertising in the current application. This statement does not cover third-party map providers, server operators, plugins, or destinations that the user chooses to connect.

## Retention and deletion

The user can stop sharing location, stop a camera stream, leave a group, or remove local app data. Clearing local app or browser data does not delete copies that were already delivered to other group members, TAK systems, or independently operated servers. The Felrax-operated relay deletes ordinary history according to the retention settings described above; encrypted copies already held by group members cannot be remotely erased by Felrax.

There is no Felrax account to delete. Email [info@felrax.app](mailto:info@felrax.app) about data held by Felrax. Include the service and approximate time involved. Never send private keys, group keys or access tokens. Contact the relevant operator for data held on independent servers.

When you email us, we use your address and the contents of your message to respond.

## Why we process personal data

Where the GDPR applies, we rely on legitimate interests (Article 6(1)(f)) to deliver the website and messages you request, make recent group history available, prevent unauthorized access and abuse, diagnose service failures and respond to support requests. We rely on legal obligations (Article 6(1)(c)) when processing is necessary to comply with applicable law, including handling data protection requests.

You can use local maps without connecting to the public relay. Online features require connection information. You can decline camera or location access and continue using features that do not need those permissions.

## User choices and rights

The user can choose whether to grant location and camera permissions, enable location sharing, select groups and map providers, and connect to optional servers or integrations. Operating-system permissions and app controls can be changed at any time.

Depending on the applicable law, you may request access, correction, erasure, restriction or a portable copy of your data. You may object to processing based on legitimate interests because of your particular situation. Where processing relies on consent, you can withdraw it at any time without affecting earlier lawful processing.

We may need more information to locate your records or verify your request. We cannot read encrypted group content without the group key. You may lodge a complaint with your local supervisory authority or the [Estonian Data Protection Inspectorate](https://www.aki.ee/en).

## Changes and contact

We update this notice when our practices change. The current version is available at [felrax.app/privacy-policy](https://felrax.app/privacy-policy).

Privacy contact: [info@felrax.app](mailto:info@felrax.app).
