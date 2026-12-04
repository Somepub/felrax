# Felrax privacy policy

Last reviewed against the repository: 4 December 2026.

This notice describes the Felrax Android, Windows, Linux, and browser applications and the Felrax-operated relay. A server or integration selected and operated by someone else has its own operator and privacy practices.

## Who operates Felrax

Felrax is provided by Mallor Kingsepp. For privacy questions or requests, contact [info@felrax.app](mailto:info@felrax.app).

Felrax does not require a Felrax account, email address, or password. The app creates a device identity and lets the user choose a callsign.

## Information kept on the device

The app stores settings and working data needed to run Felrax. Depending on the features used, this can include the callsign, device keys and identifier, group names and membership, group keys, map objects, cached message history, location and track history, map settings, and imported offline map files.

Storage is platform-specific. Native profile data is protected using platform facilities where supported. Browser data is stored per site origin in browser storage; clearing the browser's Felrax site data removes it. Map archives and other local caches can use separate storage from the profile.

Android's current app configuration allows operating-system backup. Android may include app files in device backup according to the device's backup settings. The Felrax profile is encrypted with a key held by Android Keystore, so a restored profile may not be usable if that key is not available on the restored device. Backup inclusion depends on Android and the app's configured backup rules.

## Information shared through Felrax groups

When the user enables location sharing and grants location permission, Felrax reads device location and can send position reports to the selected groups. Location may continue to be read while the app is in the background when the user has enabled sharing and Android permits the location foreground service to run. The user can turn location sharing off in the app and revoke operating-system permission.

The user may also send map objects, messages, group events, and camera-stream signaling to selected groups. Camera video is sent to the selected viewers using the chosen media transport.

The default **Static Group Key** protocol encrypts Felrax group payloads on the sending device. The relay stores and forwards encrypted envelopes; it does not have the group key needed to read those payloads. Group members who hold the key can read the group content. Removing a member does not erase copies already received or guarantee that a previously distributed key has been erased from that device.

Some builds or integrations may support **Transport-only** mode. In that mode Felrax does not encrypt the application payload. The transport may encrypt traffic in transit, but its server or operator may be able to read the payload. Use it only when the selected transport and its operator are trusted.

Even when payloads are encrypted, the relay processes routing and delivery information needed to operate, including group identifiers, a stable sender device identifier, envelope arrival time, and envelope size. The hosting network can also observe the connecting IP address. These values do not contain the plaintext map object or message body in Static Group Key mode, but stable identifiers and activity metadata can still be sensitive.

## Felrax relay storage and retention

The Felrax server stores accepted envelopes so it can deliver live messages and provide history to group clients. The server software defaults to deleting ordinary history after 30 days, subject to earlier limits of 1,000,000 envelopes or 1 GiB of history. The server operator can change these limits. Server and reverse-proxy access-log behavior and retention depend on the deployment and must be confirmed by the operator before publication.

If the user connects to a self-hosted Felrax server, that server's administrator controls its storage, logs, retention settings, and access. Felrax cannot apply the public relay's retention settings to an independently operated server.

## Other connections and service providers

Felrax can request map tiles from the provider selected by the user. That provider receives network requests, including the requested tile area and connection information such as the IP address, under its own privacy terms. Offline map files can be used without making tile requests after they are available locally.

Native clients can connect to user-configured TAK servers, gateways, plugins, and other Felrax servers. Information sent to those destinations is available to their operators according to the selected protocol and configuration. A plain TCP connection does not provide application-level Felrax encryption. Check the destination's security and privacy practices before sending information.

Felrax does not include advertising in the current application. This statement does not cover third-party map providers, server operators, plugins, or destinations that the user chooses to connect.

## Retention and deletion

The user can stop sharing location, stop a camera stream, leave a group, or remove local app data. Clearing local app or browser data does not delete copies that were already delivered to other group members, TAK systems, or independently operated servers. The Felrax-operated relay deletes ordinary history according to the retention settings described above; encrypted copies already held by group members cannot be remotely erased by Felrax.

Felrax has no user account to delete. To ask about information held by a Felrax-operated service, email [info@felrax.app](mailto:info@felrax.app). Requests relating to a self-hosted or third-party server must be sent to that server's operator.

## User choices and rights

The user can choose whether to grant location and camera permissions, enable location sharing, select groups and map providers, and connect to optional servers or integrations. Operating-system permissions and app controls can be changed at any time.

Where data-protection law applies, users may have rights to access, correct, erase, restrict, or object to processing, and to lodge a complaint with their local supervisory authority. Contact Felrax at the address above to make a request. Requests may be limited where Felrax cannot identify a device or locate data in encrypted envelopes.

## Changes and contact

This notice may be updated when Felrax's data practices or services change. The latest version should be published at the privacy-policy URL linked from the app and store listings.

Privacy contact: [info@felrax.app](mailto:info@felrax.app).

