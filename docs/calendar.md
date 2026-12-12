# Google Calendar in Arch

Click the **Waybar clock** or run `arch calendar` to open the popup. Arch can display your Google Calendar events, public holidays and desktop reminders. Access is **read-only**. Create, edit or delete events in [Google Calendar](https://calendar.google.com/).

## Sign in

1. Click **Sign in** beside Google Calendar at the bottom of the popup.
2. Choose your Google account in the browser and approve read-only calendar access.
3. Return to Arch. If the popup closed when the browser opened, click the clock again.
4. Wait for **Synced**, then select a date to see its agenda.

You can keep browsing dates during sign-in. Click **Cancel** to stop. If three minutes pass, start again with **Sign in**.

A configured installation needs no API key, credentials file from you or personal Google Cloud project. If the footer says **Not configured**, see [Troubleshooting](#sync-and-troubleshooting).

## Read your agenda

- Use the arrows to change months. Select a day to update the agenda or click **Today** to return to the current date.
- Dots below a date show event colors. A muted red dot indicates a public holiday. Red weekend numbers alone do not indicate a holiday.
- All-day entries appear first, followed by timed events in local time. Scroll the agenda to see more entries.
- Click an event with a Google Calendar link to open it in your browser. Entries without a verified link stay in the popup.

## Choose calendars and holidays

Click the **gear** in the bottom-right corner to open **Calendar settings**. Click it again to return to the agenda. Scroll within settings if you have many calendars.

| Setting | How to use it |
| --- | --- |
| **Personal Events** | Turn this on to show events from your account. Use the individual calendar switches to choose which calendars appear. |
| **Public Holidays** | Turn this on to see the selected country's holidays and observances. |
| **Holiday country** | Choose **Myanmar** or another available country. |
| **Event reminders** | Turn this on for desktop notifications from visible events. Arch uses event-specific popup reminders or the calendar defaults and respects Do Not Disturb. |
| **Automatic sync** | Choose 5, 10, 15, 30 or 60 minutes. The default is 5 minutes. |

Personal events start enabled. Holidays and reminders start disabled. Hiding a calendar in Arch keeps your Google subscription intact.

### Example — Show Myanmar holidays

1. Open **Calendar settings** and enable **Public Holidays**.
2. Select **Myanmar** under **Holiday country**.
3. If Arch shows **Subscribe in Google Calendar → Browse calendars**, follow the link and subscribe to the Myanmar holiday calendar in Google Calendar.
4. Return to Arch and click the circular arrows (**Sync now**) beside the gear. Once the sync finishes, close settings and select a marked date.

Arch never subscribes on your behalf. Google feeds can include both holidays and observances. Arch recognizes explicit English public, national or federal holiday labels. A localized or unlabeled holiday may appear as **Observance**. See [Google holiday settings](https://support.google.com/calendar/answer/13748376).

## Sync and troubleshooting

Click **Sync now** in the footer after changing an event in Google Calendar. The icon rotates while a sync runs. Opening the popup or selecting another date uses cached data. Neither action forces a refresh.

| What you see | What to do |
| --- | --- |
| **Synced** but an event is missing | Check the account shown in settings, **Personal Events** and the calendar's switch. Calendars shared with free/busy-only access lack event details. |
| **Syncing…** | Wait for the current refresh to finish. Arch prevents duplicate syncs. |
| **Offline** | Cached events may be out of date. Reconnect to the network and click **Sync now**. Without a cache, the agenda is unknown. |
| **Sync failed** | Hover over the status or run `arch calendar status` for details. If rate limited, let Arch retry automatically. |
| **Reconnect** or **Permission denied** | Click **Sign in** again and approve read access. For a managed account, ask your Workspace administrator if the app is blocked. |
| **Not configured** | Ask the package maintainer for a configured build. If you maintain this installation, check [Client selection](#client-selection). |
| **Keyring unavailable** | Unlock your desktop keyring and retry the action. |
| **Outside cached dates** | Open Google Calendar in your browser to view dates beyond Arch's roughly 400-day range in either direction. |

## Disconnect or switch accounts

Open **Calendar settings**, click **Disconnect**, then confirm with **Remove**. To switch accounts, sign in again and choose the other account.

Arch clears the local event cache, preferences, reminder history and saved refresh token. Your Google events and the installed desktop client configuration remain intact. If the keyring is locked, unlock it and retry. If Arch cannot reach Google to revoke access, remove Arch under [Google Account connections](https://myaccount.google.com/connections).

## Terminal commands

Run these in your desktop session. Login, cancellation, sync and logout run asynchronously. Check `arch calendar status` for the result.

| Command | Purpose |
| --- | --- |
| `arch calendar` | Toggle the popup. |
| `arch calendar login` | Start browser sign-in. |
| `arch calendar cancel` | Cancel a pending sign-in. |
| `arch calendar status` | Check the connection or latest sync state. |
| `arch calendar sync` | Request a refresh. |
| `arch calendar list` | List personal calendars and their visibility. |
| `arch calendar today` | Show today's visible cached events. |
| `arch calendar holidays` | List cached public holidays for the selected country. Enable Public Holidays first. |
| `arch calendar settings` | Print preferences and available countries. Change settings in the popup. |
| `arch calendar logout --confirm` | Disconnect and remove local account data without another prompt. |
| `arch calendar --help` | Show all commands, including the month grid utility. |

The list, today, holidays and settings commands print JSON that can contain private information. Avoid sharing their output in logs or issue reports.

## Privacy and storage

The refresh token lives in Secret Service. Access tokens stay in process memory. Arch uses owner-only directories under `$XDG_CONFIG_HOME/arch/calendar` for preferences and the connection marker, `$XDG_CACHE_HOME/arch/calendar` for event data, sync cursors and reminder history, and `$XDG_RUNTIME_DIR/arch-calendar` for the service socket. Configuration and cache default to ~/.config and ~/.cache. Cache files are private plaintext. Protect the desktop account and disk accordingly.

## Client selection

Arch first checks `$XDG_CONFIG_HOME/arch/calendar/credentials.json`, normally `~/.config/arch/calendar/credentials.json`. Keep this optional local desktop export outside the repository with mode 0600. If absent, Arch uses the distributor’s `ARCH_CALENDAR_CLIENT_FILE` or falls back to `/etc/arch/calendar-client.json`. A malformed local override disables sign-in until corrected. End users of a configured package need no local file or API key.

## Distribution setup

The distributor performs these steps once per environment.

1. Create a Google Cloud project and enable **Google Calendar API**. In Google Auth Platform, configure Branding, support and developer contacts, authorized domains, home page and privacy policy. Set the audience to **External** to support accounts outside your organization.
2. Add only `https://www.googleapis.com/auth/calendar.readonly` under Data Access. Create a **Desktop app** OAuth client. Follow Google's [desktop OAuth guide](https://developers.google.com/identity/protocols/oauth2/native-app). Arch uses a random port on IPv4 loopback, PKCE S256, a random state and offline consent. It needs neither an API key nor a hosted callback.
3. Package the downloaded desktop client JSON outside the repository at `/etc/arch/calendar-client.json` on the target system. The service expects the Google export with `installed.client_id` and `installed.client_secret`. A distributor can set `ARCH_CALENDAR_CLIENT_FILE` to an alternate absolute file path in the session environment before starting Arch. Only the path belongs in the environment. Keep the file owned by the installer and readable by the intended desktop users. Desktop clients are public clients. A distributed client secret cannot be kept confidential. Never substitute a web server secret, service account, or user credential. Restart the desktop session after changing clients and reconnect.
4. Ensure libsoup3, a TLS trust store, the desktop OpenURI portal, libsecret's secret-tool and an unlocked Secret Service keyring are available. Arch uses the existing popup session and notification daemon. End users of a configured package only install Arch and authorize it in the browser.

External **Testing** allows up to 100 listed test users. Calendar authorization for test users expires after seven days, including offline refresh grants. Use separate testing and production projects. For general distribution publish **In production** and complete sensitive-scope verification. Prepare an explanation of each data use, a consent-flow demonstration, domain verification and the privacy disclosures Google requires. Publishing alone does not grant verification. Unverified sensitive-scope apps may show warnings and face a lifetime 100-user cap. Workspace administrators can block access or require an allowlisted client even after verification. See [Audience](https://support.google.com/cloud/answer/15549945), [OAuth verification](https://support.google.com/cloud/answer/13463817) and [Workspace app controls](https://support.google.com/a/answer/7281227).

## Synchronization details

The service reads [calendarList.list](https://developers.google.com/workspace/calendar/api/v3/reference/calendarList/list), the event color palette and [events.list](https://developers.google.com/workspace/calendar/api/v3/reference/events/list). Google expands recurring instances and exceptions. Sparse changes use events.get. Event cursors advance only after all pages succeed. A 410 resets that calendar. Arch rebuilds its window of approximately 400 days on either side of the current date each month. The two partial boundary dates are excluded. Timed events use local time. All-day events retain Google's calendar dates and exclusive ends. Outside this window the popup reports missing coverage. Selecting dates and opening the popup do not trigger network calls.

The country selector combines subscribed holiday feeds with [published country identifiers](https://federicoscodelaro.com/blog/2024-02-01-google-calendar-holidays-ics/). Google determines availability.

Arch rebuilds reminder schedules from visible cached events and records delivered reminder keys. Date-only events use local midnight as the start time. A two-minute grace period avoids a backlog after suspension. Google handles email reminders.
