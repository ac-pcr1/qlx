# Access: accounts, roles, authenticator codes

Built in the Rust server (`crates/studio-lx/src/look/access.rs`, `accounts.rs`) and the panel (`public/look/accounts.js`).
Design: the access spec in the project files (2026-12-05-access.md). This is build step 2 (accounts and roles) plus the
authenticator part of step 3. Zones are a trusted-network list; device keys, the on-air remote banner, panic-release-only-in-the-control-room
and peer stations are not built.

## The short version

- **No accounts: nothing changes.** Anyone runs and edits; SETUP needs the Setup PIN (`--setup-pin` or first unlock).
- **Add accounts** in SETTINGS > SYSTEM > SETUP > ACCOUNTS (Admin, or the Setup PIN). From then on, a caller with no sign-in gets
  the ACCESS POLICY role (default Operator) on a trusted network and View elsewhere.
- **Sign in** on SETTINGS > USER > PREFERENCES > YOUR ACCOUNT, or on the SETUP unlock page (name + password; blank name = Setup PIN).

## Roles

| Role | Can |
| --- | --- |
| View | look at everything (state, levels, log, 3D); nothing that fires or changes |
| Operator | fire looks, FX, subs, manual, rundown; deck keys (`/api/deck/press`) |
| Programmer | + edit looks, groups, palettes, subs, FX, talent; save and open show files |
| Engineer | + SETUP: patch, universes, outputs, triggers, pair, paths, settings |
| Admin | + accounts and the access policy |

The server enforces it, not the panel: every command is checked as it runs (`exec_one`), every other write route by `role_needed`
in `server.rs`. A View session that types FIRE gets `READ ONLY` in the log and on screen. Automation (RossTalk, closures, OSC,
TSL, the pair, kiosks with their own key) is not an account and is not affected.

## Where you are

`policy.trusted` is a list of addresses or networks (`10.1.2.0/24`). Empty means every address is the control room (one room, no
zones: the default). With a list: loopback and the listed networks are trusted; anything else, and anything a proxy forwarded,
is not. Untrusted and not signed in = View. Untrusted sign-in needs an authenticator code (policy below). The shared Setup PIN
does not open SETUP from an untrusted address once accounts exist.

## Authenticator codes (TOTP)

Standard 6-digit, 30 s, SHA-1 (Google Authenticator, Microsoft Authenticator, 1Password...). YOUR ACCOUNT > AUTHENTICATOR shows the
key and an `otpauth://` link (no QR code is drawn; type the key into the app), then asks for a code to confirm and shows 8
one-time recovery codes once. A code can't be used twice. Policy `totp`: `off`, `remote` (default: required off the trusted
networks; an account with no authenticator can't sign in from there), `all`. An account that has an authenticator always needs it.

## Recovery (nobody locked out)

0. **Override PIN**, if one was set when the show was set up: type it where the Setup PIN goes and SETUP opens. Set, change
   or remove it in SETTINGS > SYSTEM > MACHINE > SETUP PIN (Admin, or an unlocked Setup PIN). There is no built-in code:
   without one set, there is no override. It is kept as a salted hash in `<show>.access.json` (`override`), never in the
   show file, has the same five-tries limit as the PIN, obeys the same trusted-network rule, and each use is written to the
   Trigger Log. Set it on each copy of an A/B pair. Choose it early: it can only be set from an already open SETUP.
1. **Setup PIN**, from a trusted address: opens SETUP as Admin, so add or fix accounts (ADD, PASSWORD..., RESET 2FA).
2. **Recovery codes** from enrolment: one per use, in place of the authenticator code.
3. **On the controller itself:** `studio-lx --show=<show file> --recover-access=NAME` makes NAME an Admin with a new random password
   (printed once) and no authenticator. Needs file access to the machine, which is the point. No restart needed.
4. The last enabled Admin can't be disabled, demoted or deleted.

## Sessions

One key per sign-in, kept in the browser tab and sent as `x-qlx-setup` (the same header as the Setup PIN, so nothing about Raritan KVM or
tablets changed: no cookies, no hover, no address binding, a name and password typed once). Accounts: 8 h idle by default (`policy.sessionMin`);
Setup PIN: 30 min as before. Disabling an account, deleting it, resetting its password or changing your own password ends its sessions
at once; a role change applies to the next request. Sessions live in memory: a controller restart signs everyone out, and on an A/B pair
each copy has its own sessions.

## Files and the A/B pair

Accounts live in `<show>.access.json` beside the Setup PIN and kiosk keys (never in the show file, history or exports). The Setup PIN
hash format is unchanged and still works in Node and Rust; the Node server ignores the new `users` and `policy` keys. Passwords are
PBKDF2-SHA1, 100 000 rounds, random salt (same as the PIN). Five wrong tries from an address, or against a name, locks that address or
name for a minute.

The pair does **not** sync accounts: add them on both copies, or copy the `.access.json` across (it carries the PIN too). A follower
forwards commands to the leader without the user's role check (the pair key is the trust), so set up both the same.

## API

`GET /api/auth/whoami`; `POST /api/auth/login {user, password, code?}` (answers `needCode` when one is wanted); `/logout`; `/password {old,new}`;
`/totp/begin`, `/totp/confirm {code}`. Admin: `GET /api/auth/users`; `POST /api/auth/user {name, password, role}`, `/user/set {name, role?,
disabled?, password?, totpOff?}`, `/user/delete {name}`, `/policy {anonymous?, trusted?, totp?, sessionMin?}`. The log's `who` carries the
account name, role and address.

## Not done

Device keys and per-device roles; the "remote person fired while ON AIR" confirm and banner; panic/work-light release only from the control room;
signed station-to-station calls; QR codes; syncing accounts across the pair; Node parity (Node ignores accounts and stays on the PIN).
