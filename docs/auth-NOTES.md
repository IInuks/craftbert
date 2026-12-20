# cb-auth notes

Microsoft device-code login → Xbox Live → XSTS → Minecraft → entitlements → profile,
plus accounts storage. No dependency on other craftbert crates.

## Public API

```rust
// Login / refresh
Authenticator::new(client_id: Option<&str>) -> Result<Authenticator>        // None/"" → NoClientId
Authenticator::with_endpoints(client_id, Endpoints) -> Result<Authenticator> // tests / mocks
auth.start_login().await -> Result<DeviceCode>   // {user_code, verification_uri, expires_in, interval, message, device_code}
auth.poll_login(&DeviceCode, &CancelToken).await -> Result<Account>   // polls, then full chain
auth.poll_msa_token(&DeviceCode, &CancelToken).await -> Result<MsaTokens>
auth.login_with_msa(MsaTokens).await -> Result<Account>
auth.refresh(&Account).await -> Result<Account>  // MSA refresh token → full chain (rotated refresh token)
auth.refresh_msa(refresh_token).await -> Result<MsaTokens>
auth.owns_game(mc_token).await -> Result<bool>
auth.profile(mc_token).await -> Result<Profile>  // 404 → NoProfile
// Skin / cape (all return the updated Profile; Profile::apply_to(&mut Account) copies it)
auth.upload_skin(mc_token, png: Vec<u8>, SkinVariant::{Classic,Slim}).await
auth.set_skin_url(mc_token, url, variant).await
auth.reset_skin(mc_token).await
auth.set_cape(mc_token, Some(cape_id) | None).await

CancelToken::new() / .cancel() / .is_cancelled()   // Clone; cancel from a UI button
Endpoints { msa, xbl, xsts, minecraft }  // Default = real services; Endpoints::single(base) for tests

// Accounts
Account { id: Uuid, name, kind: AccountKind::{Msa,Offline}, mc_token, mc_expires: i64 (unix s),
          msa_refresh_token: Option, xuid: Option, skin_url: Option, skin_variant,
          cape: Option<Cape>, capes: Vec<Cape>, dev: bool }
Cape { id, alias, url, active }
Account::offline(name) -> Result<Account>   // dev = true, UUID = vanilla offline UUID
account.is_expired()                         // 5 min margin; offline never expires
account.launch_auth(msa_client_id: Option<&str>) -> LaunchAuth
LaunchAuth { name, uuid (no dashes), access_token, user_type ("msa"|"legacy"), xuid ("0" if unknown),
             client_id (base64 of the MSA client id, "" offline) }
offline_uuid(name) -> Uuid, is_valid_name(name) -> bool

AccountStore::load(dir) -> Result<AccountStore>   // <dir>/accounts.json, missing → empty
store.save()                                      // atomic (tmp + fsync + rename), mode 0600
store.accounts(), get(id), active(), active_id(), set_active(id), upsert(acc), remove(id)
store.ensure_fresh(&auth, id).await -> Result<Account>   // refreshes + saves if expired
store.ensure_active_fresh(&auth).await

// Errors
AuthError::{NoClientId, AppRegistrationInvalid, AppNotApproved, DeviceCodeExpired, LoginDeclined,
  Cancelled, RefreshTokenInvalid, NoXboxAccount, XboxCountryBlocked, AdultVerificationRequired(code),
  ChildAccount, Xsts{code,message}, GameNotOwned, NoProfile, RateLimited, Network, Unexpected{..},
  AccountNotFound, NotMsa, InvalidName, InvalidSkin, Io, Json}
err.user_message() -> String   // German text for the UI
err.code() -> &'static str     // stable snake_case code
NO_CLIENT_ID_HELP: &str        // German setup instructions
```

Behaviour details:
- XSTS XErr: 2148916233 → NoXboxAccount, …235 → XboxCountryBlocked, …236/…237 →
  AdultVerificationRequired, …238 → ChildAccount, others → Xsts.
- MSA `invalid_client` / `unauthorized_client` → AppRegistrationInvalid (wrong account type,
  public client flows off, unknown id). `login_with_xbox` 403 or "Invalid app registration" →
  AppNotApproved (Mojang has not approved the client id yet).
- Entitlements empty + profile 404 → GameNotOwned. Entitlements present + 404 → NoProfile.
  Entitlements empty but a profile exists (Game Pass) → login succeeds (warning logged).
- xuid: from XSTS `xid` if present, otherwise the `xuid` claim of the Minecraft JWT.
- `slow_down` while polling adds 5 s to the interval; polling stops at `expires_in`.
- Offline accounts: `access_token "0"`, `user_type "legacy"`, never refreshed.

## Testing

`cargo test -p cb-auth`: wiremock tests for the success path, every XErr, expired device code
(server error and deadline), declined, cancel, refresh, ensure_fresh (+ saved file), invalid
refresh token, game not owned, no profile, invalid app registration, Mojang 403, skin/cape;
store tests in tempdirs (0600, atomic write leaves no tmp file).

Real test (needs a client id, see below):

```
cargo run -p cb-auth --example login -- <client-id>                  # only show the profile
cargo run -p cb-auth --example login -- <client-id> --save /tmp/cbtest   # store accounts.json there
cargo run -p cb-auth --example login -- <client-id> --refresh /tmp/cbtest
```

## Anleitung: eigene Microsoft-Client-ID + Mojang-Freigabe

craftbert benutzt **keine** fremde Client-ID. Du brauchst eine eigene (kostenlos):

1. Gehe auf <https://portal.azure.com> und melde dich mit einem Microsoft-Konto an
   (darf dein normales Konto sein; falls nach einem „Verzeichnis/Mandanten“ gefragt wird,
   reicht das Standardverzeichnis, das beim ersten Login angelegt wird).
2. Suche oben nach **„App-Registrierungen“** → **„Neue Registrierung“**.
3. Name: z. B. `craftbert`. Unterstützte Kontotypen:
   **„Nur persönliche Microsoft-Konten“** (Personal Microsoft accounts only).
   Umleitungs-URI leer lassen → **„Registrieren“**.
4. Links **„Authentifizierung“** → ganz unten **„Erweiterte Einstellungen“** →
   **„Öffentliche Clientflows zulassen“ = Ja** (das erlaubt den Gerätecode-Flow) → **Speichern**.
5. Auf der **Übersicht** die **„Anwendungs-ID (Client)“** kopieren (eine UUID) und in
   `settings.toml` eintragen: `msa_client_id = "…"`.
6. **Mojang-Freigabe:** Neue App-IDs dürfen die Minecraft-API erst nach einer Prüfung nutzen.
   Formular <https://aka.ms/mce-reviewappid> ausfüllen (Client-ID aus Schritt 5, Tenant-ID
   von der Übersichtsseite, kurze Beschreibung „eigener Minecraft-Launcher“) und absenden.
   Die Prüfung kann Tage bis Wochen dauern; eine Bestätigung kommt per E-Mail.
7. Testen: `cargo run -p cb-auth --example login -- <client-id>`.
   - Vor der Freigabe klappt die Microsoft-Anmeldung, danach kommt aber der Fehler
     `app_not_approved` („noch nicht für die Minecraft-API freigeschaltet“) – das ist normal.
   - Fehler `app_registration_invalid`: Kontotyp oder „Öffentliche Clientflows“ prüfen.

## Open

- Real login untested (no client id yet). Code/URL printing and the no-client-id path were
  checked; a dummy id against the real endpoint returned a transient Microsoft 503
  (`temporarily_unavailable`, mapped to `Unexpected`).
- `/entitlements/mcstore` is used as specified; Mojang also has `/entitlements/license`
  (not needed so far).
- Tokens are stored in plain JSON (0600), no OS keyring.
