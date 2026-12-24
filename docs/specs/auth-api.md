---
id: specs.auth-api
title: Auth API Spec
doc_type: reference
status: active
summary: Spezifiziert Endpunkte, Token-Typen, Geräteverwaltung, Passkeys und Step-up Auth für das Auth-System.
relations:
  - type: relates_to
    target: docs/adr/ADR-0006__auth-magic-link-session-passkey.md
  - type: relates_to
    target: docs/specs/auth-ui.md
  - type: relates_to
    target: docs/specs/auth-state-machine.md
---

# Auth API Spec

## Überblick

Das Auth-System basiert auf:

- Magic Links (E-Mail)
- Session Tokens
- optional Passkeys

## Begriffe

- Session: langlebiger Zugangszustand
- Magic Link Token: einmaliger Login-Token
- Step-up Auth: erneute Verifikation bei sensiblen Aktionen
- `challenge_id`: serverseitig erzeugte Kennung einer ausstehenden sensiblen Aktion, an die eine Step-up-Bestätigung gebunden wird

## Token-Typen

- `magic_link_token`: Einmal-Token für den Login via E-Mail.
- `session_access_token`: Kurzlebiger Access-Token für API-Anfragen.
  Wird bevorzugt über einen sicheren HttpOnly-Mechanismus transportiert.
- `session_refresh_token`: Langlebiger Token für die Erneuerung der Session ohne erneuten Login.

## Fehlercodes

Bei Validierungs- oder Status-Fehlern antwortet die API mit einem der folgenden Codes
(z.B. als Teil eines 400, 401 oder 403 Responses):

- `TOKEN_EXPIRED`: Der übermittelte Token ist nicht mehr gültig.
- `TOKEN_INVALID`: Der Token ist strukturell falsch, nicht (mehr) in der DB oder anderweitig ungültig.
- `SESSION_EXPIRED`: Die Session (bzw. der Refresh-Token) ist abgelaufen.
- `STEP_UP_REQUIRED`: Für diese Aktion ist eine stärkere Authentifizierung nötig (siehe Step-up Auth).

## Endpunkte

### Magic Link anfordern

`POST /auth/magic-link/request`

Request:

```json
{
  "email": "user@example.com"
}
```

Response:

`204 No Content`

*Anti-Enumeration:*
Die Antwort ist stets generisch (`204 No Content`), unabhängig davon, ob zur E-Mail ein Account existiert,
neu provisioniert wird oder die Anfrage ignoriert wurde.
Dies verhindert, dass die API zur Benutzer-Existenzprüfung (Enumeration) missbraucht werden kann.
Rate Limiting ist hierbei ein integraler Bestandteil des Abuse-Schutzes.

### Magic Link konsumieren

`POST /auth/magic-link/consume`

Request:

```json
{
  "token": "..."
}
```

Response:

```json
{
  "session": {
    "expires_at": "...",
    "device_id": "..."
  }
}
```

### Session abrufen

`GET /auth/session`

Response:

```json
{
  "authenticated": true,
  "expires_at": "...",
  "device_id": "..."
}
```

### Session erneuern

`POST /auth/session/refresh`

Request:

Der Request enthält den `session_refresh_token` (typischerweise über ein HttpOnly-Cookie).

Response:

```json
{
  "session": {
    "expires_at": "...",
    "device_id": "..."
  }
}
```

Verhalten:

- Ein erfolgreicher Refresh generiert einen neuen `session_access_token` und rotiert den `session_refresh_token`.
- Der alte `session_refresh_token` wird serverseitig invalidiert.
- Bei einem ungültigen oder abgelaufenen Refresh-Token antwortet die API mit `401 Unauthorized`.
  Der Payload enthält dabei den Fehlercode `SESSION_EXPIRED`.

### Logout

`POST /auth/logout`

### Logout alle Geräte

`POST /auth/logout-all`

### Geräte anzeigen

`GET /auth/devices`

Response:

```json
[
  {
    "device_id": "...",
    "last_active": "...",
    "current": true
  }
]
```

Ein Zugang ohne Browser trägt zusätzlich
`"access": { "name": "...", "expires_at": "..." }`.

### Gerät entfernen

`DELETE /auth/devices/:id`

### Zugang ohne Browser einrichten

`POST /auth/devices` mit `{ "name": "Werkstatt-Skript" }`

Ein Zugang ist eine weitere Sitzung desselben Accounts. Er hat genau dessen
Rechte, auch bei Antrag, Stimme und Veto, und keine eigene Stimme. commonThing
unterscheidet, kennzeichnet und prüft nicht, wer oder was ihn benutzt.

1. Die Anfrage antwortet mit `403 STEP_UP_REQUIRED` und einer `challenge_id`.
   Bestätigt wird sie wie jede andere sensible Aktion.
2. Die Bestätigung liefert den Schlüssel genau einmal:

   ```json
   {
     "device_id": "...",
     "access": { "name": "Werkstatt-Skript", "expires_at": "..." },
     "token": "ct_..."
   }
   ```

3. Jede Anfrage trägt ihn als `Authorization: Bearer ct_...`.

Regeln:

- Gespeichert wird nur ein Hash des Schlüssels. Er lässt sich nicht erneut anzeigen.
- Ein Zugang gilt 90 Tage. Ein Account hat höchstens 20, danach `409 ACCESS_LIMIT_REACHED`, beim Anfordern wie beim Bestätigen.
- Der Name hat 1 bis 80 Zeichen, sonst `422 ACCESS_NAME_INVALID`.
- Schlüssel und Browser-Cookie öffnen einander nicht. Sendet eine Anfrage beides, gilt der Schlüssel.
- Ein widerrufener, abgelaufener oder unbekannter Schlüssel ergibt
  `401` mit `code: "access_invalid"`, nie eine anonyme Antwort. So merkt ein Programm, dass
  sein Zugang endet.
- Der Widerruf über `DELETE /auth/devices/:id` wirkt ab der nächsten Anfrage und
  verlangt keine Bestätigung. `POST /auth/logout` beendet den eigenen Zugang,
  `POST /auth/logout-all` auch alle anderen.

## Passkeys

### Passkeys auflisten

`GET /auth/passkeys`

Response:

```json
[
  {
    "id": "...",
    "label": "iPhone",
    "created_at": "...",
    "last_used_at": "..."
  }
]
```

### Registrierung starten

`POST /auth/passkeys/register/options`

**Voraussetzung:** Aktive authentifizierte Session. Zusätzlich ist für
`POST /auth/passkeys/register/*` ein Step-up-Nachweis erforderlich
(vgl. Step-up-Sektion).

**Zweck:** Mit gültigem `registration_grant_id` im Request-Body erzeugt der
Endpunkt WebAuthn-Registrierungsoptionen für den eingeloggten Account. Der
Grant wird durch `POST /auth/step-up/magic-link/consume` mit Intent
`BeginPasskeyRegistration` ausgestellt (TTL 5 Min, single-use, account- und
device-gebunden). Ohne Grant liefert der Endpunkt `403 STEP_UP_REQUIRED` mit
`challenge_id`. Der Client übergibt die Optionen an
`navigator.credentials.create()`. Die serverseitig gespeicherte
`registration_id` muss im nachfolgenden
`POST /auth/passkeys/register/verify`-Schritt mitgesendet werden.

**Response `200 OK`:**

```json
{
  "registration_id": "<uuid>",
  "options": { }
}
```

- `registration_id`: UUID, die den serverseitig gespeicherten Registrierungszustand
  (In-Memory, TTL 5 Min) identifiziert. Muss im `register/verify`-Schritt übergeben werden.
- `options`: WebAuthn `CreationChallengeResponse` — enthält Challenge, RP-Parameter,
  User-Handle und Algorithmen für `navigator.credentials.create()`.
  Die Shape entspricht dem webauthn-rs-Protokoll und ist nicht weiter flachgeklopft.

**Request-Body mit Grant:**

```json
{
  "registration_grant_id": "<uuid>"
}
```

- `registration_grant_id`: Opaque Grant-ID aus `POST /auth/step-up/magic-link/consume`.
- Der Grant ist 5 Minuten gültig, single-use sowie an `account_id` und `device_id` gebunden.

**Fehlerfälle:**

| HTTP-Status | `error`-Code             | Ursache                                                            |
|-------------|--------------------------|--------------------------------------------------------------------|
| `401`       | `UNAUTHORIZED`           | Keine aktive Session                                               |
| `403`       | `STEP_UP_REQUIRED`       | Kein Grant mitgesendet; Response enthält `challenge_id`            |
| `403`       | `GRANT_INVALID`          | Grant nicht gefunden, abgelaufen, bereits verwendet oder falsche Bindung |
| `400`       | `ACCOUNT_INVALID`        | Session referenziert nicht mehr existierenden Account              |
| `503`       | `PASSKEYS_NOT_CONFIGURED`| WebAuthn ist auf diesem Server nicht konfiguriert                  |
| `500`       | `INTERNAL_SERVER_ERROR`  | Generierung der Optionen fehlgeschlagen                            |

**Architekturanmerkungen:**

- `exclude_credentials` wird aus dem `PasskeyStore` befüllt — bestehende Credentials des Accounts werden in die Exclude-Liste eingespeist (sofern vorhanden).
- Die `webauthn_user_id` des Accounts ist bei bereits persistiertem Wert dauerhaft stabil;
  bei Accounts ohne persistierten Wert ist sie lazy-backfill/prozessstabil
  (kein Writeback in dieser Phase). Writeback-Persistenz ist Voraussetzung für `register/verify`.
- Auth-Optionen/Verify, Passkey-Speicherung über Neustart, List, Remove und UI sind offen.

### Registrierung abschließen

`POST /auth/passkeys/register/verify`

**Voraussetzung:** Aktive authentifizierte Session und eine zuvor aus
`POST /auth/passkeys/register/options` erhaltene `registration_id`.

**Zweck:** Schließt die WebAuthn-Registrierung ab. Der Server verifiziert die vom
Client gelieferte `RegisterPublicKeyCredential` echt kryptographisch über
`webauthn.finish_passkey_registration(...)`. Bei Erfolg wird das `Passkey` im
account-gebundenen Credential-Store abgelegt; eine vorhandene `webauthn_user_id`
des Accounts wird in die Datenquelle zurückgeschrieben. Der Endpunkt etabliert
**keine neue Session** und setzt **keine Cookies**.

**Request-Body:**

```json
{
  "registration_id": "<uuid aus register/options>",
  "credential": { }
}
```

- `registration_id`: Opaque UUID aus dem `register/options`-Response. Single-use
  und account-gebunden. Wird vor der WebAuthn-Verifikation konsumiert, sodass
  jeder Verify-Versuch — auch ein kryptographisch fehlgeschlagener — die
  `registration_id` verbraucht. Erneute Aufrufe mit derselben ID schlagen mit
  `REGISTRATION_INVALID` fehl; der Client muss eine neue Ceremony starten.
- `credential`: Vollständige `RegisterPublicKeyCredential` aus
  `navigator.credentials.create()`. Die Shape entspricht dem webauthn-rs-Protokoll.

**Response `200 OK`:**

```json
{ "ok": true }
```

**Fehlerfälle:**

| HTTP-Status | `error`-Code                   | Ursache                                                              |
|-------------|--------------------------------|----------------------------------------------------------------------|
| `401`       | `UNAUTHORIZED`                 | Keine aktive Session                                                 |
| `503`       | `PASSKEYS_NOT_CONFIGURED`      | WebAuthn ist auf diesem Server nicht konfiguriert                    |
| `400`       | `REGISTRATION_INVALID`         | `registration_id` unbekannt, abgelaufen oder gehört zu anderem Account |
| `400`       | `CREDENTIAL_INVALID`           | WebAuthn-Verifikation der Credential-Antwort fehlgeschlagen          |
| `409`       | `CREDENTIAL_ALREADY_REGISTERED`| Credential-ID ist bereits an einen Account gebunden                  |

**Architekturanmerkungen:**

- Account-Mismatch (`registration_id` gehört einem anderen Account) ist
  non-destructive: die Registrierung bleibt für den rechtmäßigen Account
  konsumierbar (`PasskeyRegistrationStore`-Semantik).
- Eine fehlgeschlagene Credential-Verifikation verbrennt die `registration_id`
  trotzdem (consume-first-Semantik). Das ist beabsichtigt: WebAuthn-Ceremonies
  sind single-use; ein zweiter Versuch mit demselben Server-State wäre
  semantisch ungültig.
- Persistente Credential-Ablage über Neustart und ein Datenquellen-Writeback der
  `webauthn_user_id` setzen eine persistente Account-/Passkey-Datenquelle
  voraus, die in dieser Phase noch nicht existiert.

### Login starten

`POST /auth/passkeys/auth/options`

### Login abschließen

`POST /auth/passkeys/auth/verify`

### Passkey entfernen

`DELETE /auth/passkeys/:id`

## Step-up Auth

Step-up Auth wird erzwungen für folgende Endpunkte / Aktionen:

- `PUT /me/visibility` (Verortung hinzufügen/ändern)
- `PUT /auth/me/email` (E-Mail ändern; erfordert Step-up Auth. E-Mail ist identitätskritisch: Änderung erfordert den doppelten Besitznachweis aus einem aktiven authentifizierten Geräte-Kontext für den Request und der **neuen** E-Mail-Adresse für den Empfang des Tokens. Das Consume ist an denselben authentifizierten Kontext aus `account_id` und `device_id` gebunden. Ob ein anderes Konto die Adresse nutzt, zeigt erst das Consume, nie die Antwort auf den Request.)
- `POST /auth/passkeys/register/*` und `DELETE /auth/passkeys/:id` (Passkey hinzufügen/entfernen)
- `DELETE /auth/devices/:id` (sofern es sich **nicht** um das aktuell anfragende Gerät oder einen Zugang ohne Browser handelt)
- `POST /auth/devices` (Zugang ohne Browser einrichten)
- `POST /auth/logout-all` (alle Sessions widerrufen)

`POST /auth/step-up/magic-link/request` verschickt je Konto und je Empfängeradresse
höchstens so viele Links, wie `AUTH_RL_EMAIL_PER_MIN` und `AUTH_RL_EMAIL_PER_HOUR`
erlauben. Die Adresse teilt sich das Budget mit den Anmeldelinks. Darüber antwortet
die API mit `429 RATE_LIMITED`.

API Response bei fehlender Berechtigung für diese Endpunkte:

`403 Forbidden` mit Payload: `{"error": "STEP_UP_REQUIRED", "challenge_id": "..."}`

Möglichkeiten zur Auflösung:

- Passkey (bevorzugt, falls registriert)
- frischer Magic Link (als Step-up-Magic-Link)

### Step-up-Magic-Link anfordern

`POST /auth/step-up/magic-link/request`

Request:

```json
{
  "challenge_id": "..."
}
```

Response:

`204 No Content`

### Step-up-Magic-Link konsumieren

`POST /auth/step-up/magic-link/consume`

Request:

```json
{
  "token": "...",
  "challenge_id": "..."
}
```

Response:

Response ist **intent-abhängig**:

- `204 No Content` für:
  - `LogoutAll`
  - `RemoveDevice`
  - `UpdateEmail`
- `200 OK` + JSON für `BeginPasskeyRegistration`:

```json
{
  "registration_grant_id": "<uuid>"
}
```

`registration_grant_id` ist eine kurzlebige, single-use Grant-ID (TTL 5 Min, an
`account_id` + `device_id` gebunden). Sie muss anschließend bei
`POST /auth/passkeys/register/options` im Request-Body übergeben werden. Serverseitig
wird die Grant-ID nicht im Klartext gespeichert, sondern nur als SHA-256-Hash.

**Mechanik des Step-up-Magic-Links:**

Ein Step-up-Magic-Link unterscheidet sich von einem normalen Login-Link dadurch,
dass er kryptografisch an die ausstehende sensible Aktion bzw. eine serverseitige `challenge_id` gebunden ist.
Der an den Nutzer versendete Frontend-Link enthält daher zwingend beide Parameter (`?token=...&challenge_id=...`).
Die konsumierende UI muss beide Werte auslesen und an den Endpunkt `POST /auth/step-up/magic-link/consume` übergeben;
ein Fehlen eines Parameters macht den Link bereits im Frontend ungültig.
Sowohl der Step-up-Request als auch der Consume-Aufruf sind **nur aus einer aktiven Session heraus zulässig**.
Der Token ist an `account_id` und `device_id` der ausstellenden Session gebunden; ein Consume-Aufruf ohne
passende aktive Session wird mit `401 Unauthorized` abgelehnt.
Die `challenge_id` ist kurzlebig, strikt single-use und an die aktuelle Session und den Intent gebunden.
**Token-Invariante:** Der Step-up-Token wird im Token-Store nur dann entfernt, wenn `challenge_id`, `account_id` und `device_id`
korrekt übereinstimmen (Binding-Match). Schlägt ein Consume-Versuch wegen Binding-Mismatch fehl (falsche Session,
falsche `challenge_id`), bleibt der Token erhalten und ein legitimer Aufruf aus dem korrekten Kontext ist weiterhin
möglich. Ist der Binding-Match hingegen erfolgreich, der Token also bereits entfernt, und schlägt danach die
Challenge-Konsumierung fehl (Challenge abgelaufen oder bereits verbraucht), muss ein neuer Step-up-Link angefordert
werden.

Die Konsumierung dieses Links **etabliert keine neue Session**, sondern führt ausschließlich den gebundenen Intent aus:

- `LogoutAll`: alle Sessions des Accounts werden beendet, das Session-Cookie wird geleert.
  Der anfragende Client ist danach ausgeloggt.
- `RemoveDevice`: nur die Sessions des Zielgeräts werden entfernt.
  Die aktuelle Session des anfragenden Clients bleibt erhalten.
- `UpdateEmail`: die Ziel-E-Mail wird nach erneuter Eindeutigkeitsprüfung übernommen.
- `BeginPasskeyRegistration`: es wird ein `registration_grant_id` ausgestellt, der für
  den nächsten Aufruf von `POST /auth/passkeys/register/options` benötigt wird.

Es entsteht kein impliziter "Superuser"-Zustand.
Ungültige oder abgelaufene Step-up-Links werfen ein generisches `401 Unauthorized` (`TOKEN_INVALID`),
um keine semantisch reichhaltigen Fehlerdetails über abgelaufene oder fremde Challenges preiszugeben.

## Magic Link Details

- Token wird serverseitig **nur gehasht** gespeichert (Vergleich via Hash).
- Token ist strikt **einmalig nutzbar**.
- Mehrfachverwendung führt zu `401 Unauthorized`.
  Falls noch in der DB vermerkt, wird der Token sofort invalidiert.
- TTL ≤ 15 Minuten.

## Session-Modell

- **Access Token TTL**: z. B. 15 Minuten.
- **Refresh Token TTL**: z. B. 30 Tage.
- **Rotation-Regel**:
  - Der Refresh Token wird bei erfolgreicher Nutzung zur Generierung eines neuen Access Tokens ersetzt.
  - Alte, bereits benutzte Refresh Tokens werden serverseitig invalidiert.

## Device Modell

- Jede Session gehört exakt zu einem `device_id` (serverseitig generiert).
- Felder eines Devices:
  - `device_id`
  - `last_active`
  - `created_at`
- Beim Logout wird primär die dem anfragenden `device_id` zugehörige Session (inkl. Refresh Token) gelöscht.

## Session-Transport und Request-Schutz

Ein Zugang ohne Browser sendet seinen Schlüssel im `Authorization`-Header. Ein
Browser fügt ihn nie von selbst hinzu, deshalb braucht er keinen Schutz gegen
fremde Seiten. Alles Folgende gilt für Cookies.

Sobald die Session (speziell der `session_refresh_token` oder `session_access_token`)
über HttpOnly-Cookies transportiert wird, muss die API zwingend vor Cross-Site-Angriffen geschützt werden:

- Mutierende Auth-Endpunkte (wie `/auth/logout`, `/auth/logout-all`, `/auth/session/refresh`, `/auth/step-up/...`)
  und alle entsprechenden `/me/...`-Änderungen dürfen nicht ausschließlich auf die Präsenz eines Cookies vertrauen.
- Der Schutz erfolgt architekturkonform (z.B. durch SameSite-Policy `Strict`/`Lax` kombiniert mit
  expliziten CSRF-Tokens oder strengen Origin/Referer-Checks).
- Die konkrete technische Festlegung dieses Schutzes ist eine offene Architekturentscheidung,
  die zwingende Invariante lautet jedoch: Eine cookiebasierte Session ohne Request-Schutz ist unzulässig.

## Sicherheitsregeln

- Rate Limiting:
  - auf `/auth/magic-link/request` (als integraler Abuse- und Enumeration-Schutz)
- Logging:
  - Login-Versuche (Erfolg, Fehler)
  - Geräteänderungen
  - Step-up-Events
