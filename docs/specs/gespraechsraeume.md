---
id: specs.gespraechsraeume
title: Gesprächsräume
summary: Produkt- und Schnittstellenvertrag für öffentliche Gespräche mit und ohne Kartenknoten.
doc_type: specification
status: canonical
canonicality: normative
lifecycle_state: active
role: norm
organ: product
owner: product
last_reviewed: 2026-12-23
review_after: 2027-03-23
depends_on:
  - specs.garnrolle-knoten-faden
relations:
  - type: relates_to
    target: docs/specs/private-nachrichten.md
  - type: relates_to
    target: docs/specs/governance-antraege.md
  - type: relates_to
    target: docs/specs/objektlebenszyklen-und-loeschwirkungen.md
verifies_with:
  - apps/api/migrations/20261223000001_standalone_conversations.up.sql
  - apps/api/migrations/20261223000002_message_versions_references.up.sql
  - apps/api/migrations/20261223000003_governance_conversation_cutover.up.sql
  - apps/api/src/routes/standalone_conversations.rs
  - apps/api/src/routes/message_history.rs
  - apps/api/src/routes/conversations.rs
  - apps/api/tests/db_node_conversations.rs
  - apps/api/tests/db_node_conversations/standalone.rs
  - apps/api/tests/db_node_conversations/versions.rs
  - apps/api/tests/db_node_conversations/proposals.rs
  - contracts/domain/conversation.schema.json
  - contracts/domain/message.schema.json
  - contracts/machine/operations.json
  - apps/web/src/lib/components/conversation/ConversationRoom.svelte
  - apps/web/tests/conversation-rooms.spec.ts
  - apps/web/tests/node-conversation.spec.ts
attention_source_status: none
attention_source_rationale: "Öffentliche Gespräche werden gesucht und gelesen; sie erzeugen selbst keine persönliche Neuheit."
---

# Gesprächsräume

## Grundsatz

Ein Gespräch ist ein eigenständiger Gegenstand. Es kann zu einem Knoten, einem
Webgemeindezentrum oder einem Antrag gehören, es kann aber auch für sich allein
bestehen. Alle Gespräche nutzen dieselben Tabellen, dieselben Beiträge und
dieselben Schreibregeln. Es gibt keine zweite Gesprächs- oder Raumlogik.

Am Anfang steht der freie Beitrag. Ein Gespräch braucht nur einen Titel. Es hat
keinen Raumtyp und verlangt keine Einordnung.

## Gespräch eines aktiven Knotens

Das Leserecht folgt dem Knoten. Die bisherige Angabe `visibility` am Gespräch
allein sagt nichts über die aktuelle Öffentlichkeit des Knotens aus. Liste und
Detail liefern je nach lesendem Konto `node_access`. Bei `public` können
angemeldete Garnrollen schreiben. Bei `private_author` kann der Urheber des
Eintrags schreiben. Bei `private_reader` erlaubt die Kreisfreigabe nur das
Lesen. Auch der Urheber kann ein privates Gespräch nicht als öffentliche
Antragsquelle verwenden. Fehlt die Angabe bei einem aktiven Knotengespräch,
bietet die Oberfläche vorsorglich nur Lesen an. Die API prüft jeden Schreibzugriff
erneut. Bei verlorenem Lesezugriff entfernt der Raum nach der nächsten
abgelehnten Leseanfrage die Beiträge und schließt offene Aktionen.

## Gespräch ohne Knoten

Ein eigenständiges Gespräch trägt den Typ `standalone`.

- Jede angemeldete Garnrolle darf es eröffnen und darin schreiben.
- Es ist öffentlich lesbar und über seine ID dauerhaft adressierbar.
- Es entsteht nie ein künstlicher Knoten.
- Titel und Knotenbezug ändert, wer das Gespräch eröffnet hat, oder die
  Administration. Eine Änderung durch die Administration wird mit
  `title_moderated` sichtbar gemacht.
- Haben schon andere geschrieben, hinterlässt eine Umbenennung eine Spur. Sie
  steht in `title_changes` und im Raum an ihrer Stelle zwischen den Beiträgen,
  mit dem Titel, den die anderen beim Schreiben sahen. Mehrere Umbenennungen
  ohne neuen fremden Beitrag dazwischen zählen als eine. Ändert die
  Administration den Titel, werden alle früheren Titel aus der Spur gelöscht.
- Ein Gespräch ohne jeden Beitrag darf entfernt werden. Sobald ein Beitrag
  geschrieben wurde, bleibt das Gespräch bestehen, auch wenn der Beitrag
  zurückgezogen ist.

### Optionaler Kartenbezug

`related_node_id` verweist auf einen öffentlich sichtbaren Knoten. Der Verweis
macht den Knoten nicht zum Besitzer des Gesprächs:

- Private Knoten lassen sich nicht eintragen, auch nicht von ihren Besitzern.
- Wird der Knoten später nicht öffentlich, sehen den Verweis nur noch
  Garnrollen, die den Knoten lesen dürfen. Das Gespräch bleibt öffentlich.
- Wird der Knoten entfernt, verschwindet nur der Verweis.

## Gespräche finden

`GET /conversations` listet öffentliche Gespräche nach ihrer letzten
Aktivität. Gespräche von Knoten, Zentren und Anträgen erscheinen, sobald jemand
etwas beigetragen hat. Private Nachrichten, persönliche Ereignisse und Archive
behalten ihre eigenen Zugänge.

Die Liste nimmt `q` für einen Teil des Titels, `node_id` für einen Knoten,
`limit` bis 50 und den undurchsichtigen `cursor` der Vorseite.

Die Reihenfolge folgt der Aktivität. Bekommt ein Gespräch während des Blätterns
einen neuen Beitrag, rückt es an den Anfang und fehlt dann auf den folgenden
Seiten. Wer lückenlos abgleichen will, liest die erste Seite erneut.

## Oberfläche

Jedes öffentliche Gespräch öffnet denselben Raum unter `/gespraeche?id=…`, auch
das Gespräch eines Knotens, Webgemeindezentrums oder Antrags. Der Raum füllt die ganze
Ansicht. Er zeigt den Titel, die Beiträge und eine Eingabe, die beim Lesen
erreichbar bleibt. Angaben zum Gespräch, Kartenbezug, Link und Verwaltung
liegen hinter dem Titel.

- Das Lesen beginnt beim neuesten Beitrag. Neue Beiträge verschieben die
  Ansicht nicht, solange jemand weiter oben liest.
- Entwürfe bleiben nach einem Fehler erhalten. Ein erneuter Versuch sendet
  denselben `Idempotency-Key`, solange der Text gleich ist.
- Ungesendete Texte überstehen „Zurück“ und Neuladen, auch in der Maske für ein
  neues Gespräch. Sie liegen nur in diesem Browser-Tab und verschwinden mit dem
  Abmelden oder einem Kontowechsel.
- Archivierte Gespräche bleiben lesbar und nehmen nichts mehr an.
- Das Gespräch eines Antrags zeigt dessen Status und Frist und führt zum Antrag.
  Mit der Entscheidung schließt es (`lifecycle_state: closed`). Ein noch nicht
  gesendeter Entwurf bleibt dann zum Kopieren stehen, bis er verworfen wird.
- Eine angefangene Änderung am eigenen Beitrag übersteht das Neuladen ebenso, bis
  sie gespeichert oder abgebrochen ist.
- Wer angemeldet ist, kann auf jeden Beitrag antworten, einen Einwand erheben
  oder den Link dorthin kopieren. `&beitrag=…` öffnet das Gespräch an dieser
  Stelle.
- „bearbeitet“ zeigt die früheren Fassungen. Vor dem Speichern einer Änderung
  steht dabei, dass die bisherige Fassung lesbar bleibt.
- „Zurück“ führt an die Herkunft innerhalb von commonThing, bei einem direkt
  geöffneten Link in die Übersicht.

`/gespraeche` listet und durchsucht die Gespräche und beginnt neue. Ein neues
Gespräch verlangt nur einen Titel. Kartenpanels zeigen die neuesten Beiträge,
führen in den Raum und nennen verbundene eigenständige Gespräche. Geschrieben
wird nur im Raum.

## Wiederholungen

Wer nach einem Verbindungsabbruch dieselbe Anfrage mit demselben
`Idempotency-Key` erneut sendet, bekommt das vorhandene Ergebnis und erzeugt
keine Dublette. Verglichen wird mit der ursprünglichen Anfrage, nicht mit dem
heutigen Inhalt.

| Lage | Antwort |
|---|---|
| gleiche Anfrage, unverändert | `200` mit dem vorhandenen Objekt |
| gleiche Anfrage, Objekt inzwischen bearbeitet | `200` mit dem heutigen Stand |
| gleiche Anfrage, Beitrag inzwischen entfernt | `200` mit der Entfernungsmarke, ohne Text |
| anderer Inhalt unter demselben Schlüssel | `409` |

Der Schlüssel ist für Gespräche und Beiträge Pflicht und für Anträge
freiwillig. Er gilt je Garnrolle, bei Beiträgen zusätzlich je Gespräch.

Zum Vergleich speichert die API einen Fingerabdruck der Anfrage. Wird ein
Beitrag entfernt, löscht die Datenbank den Fingerabdruck in derselben Änderung.
Entfernter Text bleibt so auch nicht über Raten rekonstruierbar.

## Fassungen und Entfernung

Jede Textänderung eines öffentlichen Beitrags erzeugt eine neue Fassung mit
fortlaufender Nummer. Frühere Fassungen bleiben für alle lesbar, die den
Beitrag heute lesen dürfen. Ein Beitrag hat höchstens 100 Fassungen. Fassungen
aus der Zeit vor dieser Regel sind unbekannt und werden nicht behauptet.

Wer einen Beitrag entfernt, entfernt alle seine Fassungen, seine Kennzeichnung
und seine Bezüge. Zurück bleibt eine Marke mit `removed_by`, die zwischen
Rückzug durch die Autorschaft und Entfernung durch die Administration
unterscheidet. Wer entfernen darf, ändert sich dadurch nicht.

Private Nachrichten zählen Fassungen, bewahren frühere Texte aber nicht auf.

## Kennzeichnungen und Bezüge

Ein Beitrag braucht keine Einordnung. Wer möchte, kennzeichnet ihn als `frage`
oder `quelle`, auch nachträglich. Beiträge können bis zu fünf andere Beiträge
desselben Gesprächs nennen:

- `verweist_auf`: nimmt Bezug,
- `wendet_ein_gegen`: erhebt einen Einwand.

Ein Bezug nennt immer die gelesene Fassung. Ändert sich der genannte Beitrag,
zeigt der Bezug weiter den gemeinten Wortlaut und den Zustand `changed`. Ist
der Beitrag entfernt, bleibt nur `removed` ohne Text. Bezüge werden nach dem
Veröffentlichen nicht mehr geändert.

`aspect=frage|quelle|einwand` filtert die Beiträge. Die Anzahl je Bereich steht
in `aspects`. Die Oberfläche zeigt einen Bereich erst, wenn es dort etwas gibt.

## Vom Gespräch zum Antrag

Wer Sachanträge stellen darf, kann aus einem öffentlichen Gespräch oder
einem seiner Beiträge einen Antrag stellen. Einen verknüpften Knoten
übernimmt der Dialog nur bei bestätigter öffentlicher Sichtbarkeit. Der Dialog verlangt nur einen Titel. Er nennt den
aufgegriffenen Beitrag und schlägt die Einwände gegen ihn vor, die sich einzeln
abwählen lassen. Danach gilt das gewöhnliche Verfahren aus
`docs/specs/governance-antraege.md`. Der Raum zeigt „Anträge“, sobald es welche
gibt, und der Antrag führt zurück zu den genannten Stellen.

## Änderungen abfragen

`GET /conversations/{id}/changes?since=…` liefert den heutigen Stand aller
Beiträge, die seit einer bekannten Position geschrieben, bearbeitet oder
entfernt wurden. Der Startwert steht als `change_cursor` in der Beitragsliste,
die Fortsetzung als `next_since` in jeder Antwort. Positionen werden in der
Reihenfolge sichtbar, in der sie vergeben wurden. Wer ihnen folgt, verpasst
auch bei gleichzeitigem Schreiben nichts.

Gemeldet wird nur der Beitrag, der sich selbst geändert hat. Bezüge anderer
Beiträge auf ihn gelten damit als `changed` oder `removed`. Wer sie anzeigt,
verwirft bei `removed` auch den zitierten Wortlaut.

Antwortet die API mit `410`, kennt sie die Position nicht mehr, etwa nach einer
Wiederherstellung. Dann wird das Gespräch neu gelesen.

## Gleichzeitige Änderungen

Schreiben mehrere zugleich im Gespräch eines Knotens, wartet die API kurz (bis
etwa 1,5 Sekunden), statt sofort abzuweisen. Erst danach antwortet sie mit `503`
und `conversation_write_busy`; derselbe Versuch darf dann wiederholt werden.

Änderungen verlangen `If-Match` mit dem zuletzt gelesenen `updated_at`. Ist der
Stand veraltet, antwortet die API mit `412` und liefert den aktuellen Stand mit.
Wer genau das speichert, was schon da steht, ändert nichts: Kennzeichen und
Reihenfolge bleiben, und die Änderungsabfrage meldet nichts.

## Zugang

Oberfläche und Schnittstelle verwenden dieselben Endpunkte, Rechte und Regeln.
Handelnd ist immer die Garnrolle. Womit sie arbeitet, spielt für ihre Rechte
keine Rolle.

### Maschinenvertrag

`/openapi.json` beschreibt für Gespräche, Beiträge, private Nachrichten,
Anträge und Zugänge, was eine Anfrage enthält, was sie liefert und womit sie
abgelehnt werden kann. Quelle ist `contracts/machine/payloads.json`. Vorgänge
ohne veröffentlichte Schemas tragen `x-weltgewebe-payload: not-listed`.

Eine Ablehnung hat die Form `{ "code": "…", "message": "…" }`. Programme
richten sich nach `code`, der stabil bleibt. `message` ist für Menschen und darf
sich ändern. Gründe, die überall vorkommen können, stehen gesammelt in
`x-weltgewebe-common-codes`. Endpunkte unter `/auth` behalten zusätzlich ihre
Form mit `error` aus `docs/specs/auth-api.md`.

Die Datenbanktests zu Gesprächen vergleichen jede Antwort mit diesem Vertrag.
Eine Abweichung lässt sie fehlschlagen.
