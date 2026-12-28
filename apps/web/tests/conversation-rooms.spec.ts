import { expect, test, type Page, type Route } from "@playwright/test";
import type { ConversationMessage } from "../src/lib/api/nodeConversation";
import { countAspects, PLAIN } from "./fixtures/conversationMessages";
import { mockApiResponses } from "./fixtures/mockApi";

const ROOM_ID = "c1a6c9b1-8c4f-4e6b-a02a-2c9d6a5b6c3a";
const OWNER = { authenticated: true, account_id: "e2e-weber", role: "weber" };
const TITLE = "Wie verändert gemeinsames Reparieren eine Nachbarschaft?";

function room(overrides: Record<string, unknown> = {}) {
  return {
    id: ROOM_ID,
    conversation_type: "standalone",
    node_id: null,
    title: TITLE,
    title_moderated: false,
    created_by_account_id: "e2e-weber",
    created_by_title: "Mira",
    related_node_id: null,
    related_node_title: null,
    lifecycle_state: "active",
    visibility: "public",
    created_at: "2026-12-20T10:00:00Z",
    updated_at: "2026-12-20T10:00:00Z",
    deleted_at: null,
    ...overrides,
  };
}

function contribution(index: number): ConversationMessage {
  const time = new Date(Date.UTC(2026, 11, 20, 10, index)).toISOString();
  return {
    id: `a0000000-0000-4000-8000-${String(index).padStart(12, "0")}`,
    conversation_id: ROOM_ID,
    author_account_id: index % 2 ? "e2e-other" : "e2e-weber",
    author_title: index % 2 ? "Jonas" : "Mira",
    content: `Beitrag ${index} mit etwas Text, damit das Gespräch länger wird.`,
    created_at: time,
    updated_at: time,
    deleted_at: null,
    ...PLAIN,
  };
}

/** One room in memory; answers everything the pages ask about it. */
async function serveRoom(
  page: Page,
  state: {
    conversation: ReturnType<typeof room>;
    messages: ConversationMessage[];
  },
) {
  const seen = {
    keys: [] as string[],
    bodies: [] as unknown[],
    queries: [] as string[],
  };
  let failNextCreate = false;
  const json = (route: Route, body: unknown, status = 200) =>
    route.fulfill({
      status,
      contentType: "application/json",
      body: JSON.stringify(body),
    });
  await page.route("**/api/conversations**", (route) => {
    const url = new URL(route.request().url());
    const method = route.request().method();
    if (url.pathname === "/api/conversations" && method === "GET") {
      seen.queries.push(url.searchParams.get("q") ?? "");
      const query = (url.searchParams.get("q") ?? "").toLowerCase();
      const last = state.messages.at(-1);
      const items = String(state.conversation.title)
        .toLowerCase()
        .includes(query)
        ? [
            {
              ...state.conversation,
              last_activity_at: last?.created_at ?? "2026-12-20T10:00:00Z",
              message_count: state.messages.length,
              last_message: last
                ? {
                    author_title: last.author_title,
                    excerpt: last.content,
                    created_at: last.created_at,
                  }
                : null,
            },
          ]
        : [];
      return json(route, {
        items,
        page: { limit: 20, next_cursor: null, has_more: false },
      });
    }
    if (url.pathname === "/api/conversations" && method === "POST") {
      seen.keys.push(route.request().headers()["idempotency-key"] ?? "");
      seen.bodies.push(route.request().postDataJSON());
      if (failNextCreate) {
        failNextCreate = false;
        return route.abort("connectionreset");
      }
      return json(route, state.conversation, 201);
    }
    if (url.pathname === `/api/conversations/${ROOM_ID}`) {
      if (method === "GET") return json(route, state.conversation);
      expect(route.request().headers()["if-match"]).toBe(
        `"${state.conversation.updated_at}"`,
      );
      if (method === "DELETE") return route.fulfill({ status: 204 });
      const body = route.request().postDataJSON();
      seen.bodies.push(body);
      state.conversation = {
        ...state.conversation,
        ...body,
        updated_at: "2026-12-20T11:00:00Z",
      };
      return json(route, state.conversation);
    }
    if (url.pathname === `/api/conversations/${ROOM_ID}/messages`)
      return json(route, {
        items: state.messages,
        page: { limit: 50, next_cursor: null, has_more: false },
        change_cursor: "stand",
        aspects: countAspects(state.messages),
      });
    if (url.pathname === `/api/conversations/${ROOM_ID}/changes`)
      return json(route, {
        items: state.messages,
        next_since: "stand",
        has_more: false,
        aspects: countAspects(state.messages),
      });
    return json(route, { code: "conversation_not_found", message: "" }, 404);
  });
  return { ...seen, failNextCreate: () => (failNextCreate = true) };
}

test("Ein Gespräch entsteht ohne Kartenknoten und ein abgebrochener Versuch verdoppelt es nicht", async ({
  page,
}) => {
  await mockApiResponses(page, { auth: OWNER });
  const api = await serveRoom(page, { conversation: room(), messages: [] });

  await page.goto("/gespraeche");
  await page.getByRole("link", { name: "Gespräch beginnen" }).click();
  await expect(page.getByLabel("Worum geht es?")).toBeFocused();
  await page.getByLabel("Worum geht es?").fill(TITLE);
  // Enter in the search for an entry must not publish anything yet.
  await page.getByLabel(/^Mit einem Eintrag/).press("Enter");
  api.failNextCreate();
  await page.getByRole("button", { name: "Beginnen", exact: true }).click();
  await expect(page.getByRole("alert")).toContainText("bleibt erhalten");
  await expect(page.getByLabel("Worum geht es?")).toHaveValue(TITLE);
  await page.getByRole("button", { name: "Beginnen", exact: true }).click();

  await expect(page).toHaveURL(new RegExp(`/gespraeche\\?id=${ROOM_ID}$`));
  await expect(page.getByTestId("conversation-room")).toBeVisible();
  await expect(page).toHaveTitle(`${TITLE} · commonThing`);
  expect(api.bodies).toEqual([{ title: TITLE }, { title: TITLE }]);
  expect(api.keys[0]).toMatch(/^[0-9a-f-]{36}$/);
  expect(api.keys[1]).toBe(api.keys[0]);

  // Back never returns to the form that opened this room.
  await page.getByRole("button", { name: "Zurück" }).click();
  await expect(page.getByTestId("conversations-page")).toBeVisible();
});

test("Gespräche sind über die Suche auffindbar und öffnen im Raum", async ({
  page,
}) => {
  await mockApiResponses(page, { auth: { authenticated: false } });
  const api = await serveRoom(page, {
    conversation: room({ related_node_title: "Fahrradwerkstatt" }),
    messages: [contribution(1), contribution(2)],
  });
  await page.goto("/gespraeche");
  const entry = page.getByRole("link", {
    name: new RegExp(TITLE.slice(0, 20)),
  });
  await expect(entry).toContainText("2 Beiträge");
  await expect(entry).toContainText("Verbunden mit Fahrradwerkstatt");

  await page.getByLabel("Gespräch suchen").fill("unbekannt");
  await expect(page.getByText(/Kein Gespräch mit „unbekannt“/)).toBeVisible();
  await page.getByLabel("Gespräch suchen").fill("reparieren");
  await entry.click();
  await expect(page.getByTestId("conversation-room")).toBeVisible();
  expect(api.queries).toContain("unbekannt");

  // Reading needs no Garnrolle, writing does.
  await expect(page.getByText("Beitrag 2 mit etwas Text")).toBeVisible();
  await expect(page.getByRole("link", { name: "Melde dich an" })).toBeVisible();
  await page.getByRole("button", { name: "Zurück" }).click();
  await expect(page.getByTestId("conversations-page")).toBeVisible();

  // The menu leads out of a room as well.
  await entry.click();
  await expect(page.getByTestId("conversation-room")).toBeVisible();
  await page.getByTestId("site-menu-trigger").click();
  await page.getByRole("link", { name: "Gespräche", exact: true }).click();
  await expect(page.getByTestId("conversations-page")).toBeVisible();
});

test("Ein neuer Suchtext vermischt sich nicht mit weiteren Seiten der alten Liste", async ({
  page,
}) => {
  await mockApiResponses(page, { auth: { authenticated: false } });
  await page.route("**/api/conversations?**", (route) => {
    const query = new URL(route.request().url()).searchParams;
    const found = query.get("q") === "garten";
    return route.fulfill({
      json: {
        items: [
          {
            ...room({ title: found ? "Garten am Kanal" : TITLE }),
            id: found ? "c2a6c9b1-8c4f-4e6b-a02a-2c9d6a5b6c3a" : ROOM_ID,
            last_activity_at: "2026-12-20T10:00:00Z",
            message_count: 0,
            last_message: null,
          },
        ],
        page: {
          limit: 20,
          // A page of the old list would answer the new search incompletely.
          next_cursor: found ? null : "seite-2",
          has_more: !found,
        },
      },
    });
  });
  const requests: string[] = [];
  page.on("request", (request) => {
    if (request.url().includes("/api/conversations?"))
      requests.push(new URL(request.url()).search);
  });
  await page.goto("/gespraeche");
  await expect(
    page.getByRole("button", { name: "Weitere Gespräche" }),
  ).toBeVisible();
  // Both within the pause that the search waits for further letters.
  await page.evaluate(() => {
    const input = document.querySelector<HTMLInputElement>(
      "#conversation-search",
    )!;
    input.value = "garten";
    input.dispatchEvent(new Event("input", { bubbles: true }));
    [...document.querySelectorAll("button")]
      .find((button) => button.textContent?.includes("Weitere Gespräche"))
      ?.click();
  });
  await expect(
    page.getByRole("link", { name: /Garten am Kanal/ }),
  ).toBeVisible();
  await expect(page.getByText(TITLE)).toHaveCount(0);
  expect(requests.filter((search) => search.includes("garten"))).toEqual([
    expect.not.stringContaining("cursor"),
  ]);
});

for (const [name, viewport] of [
  ["Telefon", { width: 360, height: 640 }],
  ["Desktop", { width: 1366, height: 768 }],
] as const) {
  test(`Der Raum füllt die Ansicht und hält Titel und Eingabe erreichbar (${name})`, async ({
    page,
  }) => {
    await page.setViewportSize(viewport);
    await mockApiResponses(page, { auth: OWNER });
    await serveRoom(page, {
      conversation: room(),
      messages: Array.from({ length: 30 }, (_, index) =>
        contribution(index + 1),
      ),
    });
    await page.goto(`/gespraeche?id=${ROOM_ID}`);

    // The newest contribution is where reading starts.
    await expect(page.getByText("Beitrag 30 mit")).toBeInViewport();
    const heading = page.getByRole("button", { name: TITLE });
    const draft = page.getByLabel("Neuer Beitrag");
    await expect(heading).toBeInViewport({ ratio: 1 });
    await expect(draft).toBeInViewport({ ratio: 1 });
    expect(
      await page.evaluate(
        () => document.documentElement.scrollWidth - window.innerWidth,
      ),
    ).toBeLessThanOrEqual(0);

    // The details open in view, even far down in a long conversation.
    await heading.click();
    await expect(heading).toHaveAttribute("aria-expanded", "true");
    await expect(
      page.getByRole("button", { name: "Link kopieren" }),
    ).toBeInViewport({ ratio: 1 });
    await heading.click();

    const before = (await draft.boundingBox())!.height;
    await draft.fill("Zeile\n".repeat(5));
    expect((await draft.boundingBox())!.height).toBeGreaterThan(before);
    for (const button of await page
      .getByTestId("conversation-room")
      .getByRole("button")
      .all()) {
      const box = await button.boundingBox();
      if (box)
        expect(Math.min(box.width, box.height)).toBeGreaterThanOrEqual(43);
    }
    await expect(page.locator(".room [style]")).toHaveCount(0);
  });
}

test("Verspätete ältere Beiträge verschieben die nächste Seite nicht", async ({
  page,
}) => {
  await mockApiResponses(page, { auth: OWNER });
  await serveRoom(page, { conversation: room(), messages: [] });
  let answer = () => {};
  const answered = new Promise<void>((resolve) => (answer = resolve));
  await page.route(
    `**/api/conversations/${ROOM_ID}/messages?**`,
    async (route) => {
      const older = route.request().url().includes("cursor=");
      if (older) await answered;
      await route.fulfill({
        json: {
          items: Array.from({ length: 25 }, (_, index) =>
            contribution(index + (older ? 1 : 30)),
          ),
          page: {
            limit: 25,
            next_cursor: older ? null : "aelter",
            has_more: !older,
          },
          change_cursor: "stand",
          aspects: countAspects([]),
        },
      });
    },
  );
  await page.goto("/gespraeche");
  await page
    .getByRole("link", { name: new RegExp(TITLE.slice(0, 20)) })
    .click();
  await page.getByRole("button", { name: "Ältere Beiträge laden" }).click();
  await page.getByRole("button", { name: "Zurück" }).click();
  await expect(page.getByTestId("conversations-page")).toBeVisible();

  await page.evaluate(() => {
    const scrolled = window as unknown as { scrolled: boolean };
    window.scrollTo = () => (scrolled.scrolled = true);
  });
  const response = page.waitForResponse(/cursor=aelter/);
  answer();
  await response;
  await page.waitForTimeout(200);
  expect(await page.evaluate(() => "scrolled" in window)).toBe(false);
});

test("Neue Beiträge stören das Lesen weiter oben nicht", async ({ page }) => {
  await mockApiResponses(page, { auth: OWNER });
  const messages = Array.from({ length: 30 }, (_, index) =>
    contribution(index + 1),
  );
  await serveRoom(page, { conversation: room(), messages });
  await page.goto(`/gespraeche?id=${ROOM_ID}`);
  await expect(page.getByText("Beitrag 30 mit")).toBeInViewport();
  await page.evaluate(() => window.scrollTo(0, 0));
  messages.push(contribution(31));

  const jump = page.getByRole("button", { name: "Neue Beiträge ansehen" });
  await expect(jump).toBeVisible({ timeout: 8_000 });
  expect(await page.evaluate(() => window.scrollY)).toBe(0);
  await jump.click();
  await expect(page.getByText("Beitrag 31 mit")).toBeInViewport();
  await expect(jump).toHaveCount(0);
});

test("Wer das Gespräch begonnen hat, ändert Titel und Verbindung versionsgebunden", async ({
  page,
}) => {
  await mockApiResponses(page, { auth: OWNER });
  const state = {
    conversation: room({
      related_node_id: "n1",
      related_node_title: "Werkstatt",
    }),
    messages: [contribution(1)],
  };
  const api = await serveRoom(page, state);
  await page.goto(`/gespraeche?id=${ROOM_ID}`);
  await page.getByRole("button", { name: TITLE }).click();
  await expect(
    page.getByRole("link", { name: "Werkstatt auf der Karte zeigen" }),
  ).toHaveAttribute("href", "/map?focus=node:n1");
  await expect(
    page.getByRole("button", { name: "Leeres Gespräch entfernen" }),
  ).toHaveCount(0);

  await page
    .getByRole("button", { name: "Titel und Verbindung ändern" })
    .click();
  await page.getByLabel("Titel", { exact: true }).fill("Reparieren verbindet");
  await page.getByRole("button", { name: "Speichern" }).click();
  await expect(page.getByRole("status")).toHaveText("Gespeichert.");
  await expect(
    page.getByRole("heading", { name: "Reparieren verbindet" }),
  ).toBeVisible();
  expect(api.bodies).toEqual([{ title: "Reparieren verbindet" }]);
});

test("Fremde sehen keine Verwaltung, unbekannte Räume enden freundlich", async ({
  page,
}) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: "e2e-other", role: "weber" },
  });
  await serveRoom(page, { conversation: room(), messages: [] });
  await page.goto(`/gespraeche?id=${ROOM_ID}`);
  await page.getByRole("button", { name: TITLE }).click();
  await expect(
    page.getByRole("button", { name: "Link kopieren" }),
  ).toBeVisible();
  await expect(
    page.getByRole("button", { name: /ändern|entfernen/ }),
  ).toHaveCount(0);

  await page.goto("/gespraeche?id=00000000-0000-4000-8000-000000000000");
  await expect(page.getByText(/Dieses Gespräch gibt es nicht/)).toBeVisible();
  await page.getByRole("link", { name: "Zu allen Gesprächen" }).click();
  await expect(page.getByTestId("conversations-page")).toBeVisible();
});

test("Ein offener Editor schließt, wenn der Eintrag nur noch zum Lesen freigegeben ist", async ({
  page,
}) => {
  await mockApiResponses(page, { auth: OWNER });
  const node = { conversation_type: "node", node_id: "n1" };
  const state = {
    conversation: room({ ...node, node_access: "public" }),
    messages: [contribution(2)],
  };
  await serveRoom(page, state);
  await page.goto(`/gespraeche?id=${ROOM_ID}`);
  await page.getByRole("button", { name: /^Aktionen/ }).click();
  await page.getByRole("button", { name: "Bearbeiten" }).click();
  await expect(page.getByLabel("Beitrag bearbeiten")).toBeVisible();
  state.conversation = room({ ...node, node_access: "private_reader" });
  await page.evaluate(() =>
    document.dispatchEvent(new Event("visibilitychange")),
  );
  await expect(page.getByText(/Du kannst hier nur mitlesen/)).toBeVisible();
  await expect(page.getByLabel("Beitrag bearbeiten")).toHaveCount(0);
  await expect(page.getByLabel("Neuer Beitrag")).toHaveCount(0);
  await expect(page.getByText("Beitrag 2 mit")).toBeVisible();
});

test("Kreisfreigabe erlaubt Lesen ohne Antwort oder öffentlichen Antrag", async ({
  page,
}) => {
  await mockApiResponses(page, { auth: OWNER });
  const state = {
    conversation: room({
      conversation_type: "node",
      node_id: "n1",
      node_access: "private_reader",
    }),
    messages: [contribution(2)],
  };
  await serveRoom(page, state);
  await page.goto("/gespraeche");
  const link = page.getByRole("link", { name: /Privater Eintrag · Nur lesen/ });
  await link.click();
  await expect(page.getByText("Beitrag 2 mit")).toBeVisible();
  await expect(page.getByText(/Du kannst hier nur mitlesen/)).toBeVisible();
  await expect(page.getByLabel("Neuer Beitrag")).toHaveCount(0);
  await page.getByRole("button", { name: TITLE }).click();
  await expect(page.getByText(/Nur wer diesen privaten Eintrag/)).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Sachantrag stellen" }),
  ).toHaveCount(0);
  await page.getByRole("button", { name: /^Aktionen/ }).click();
  await expect(
    page.getByRole("button", {
      name: /Antworten|Einwand erheben|Bearbeiten|Entfernen|Als Antrag stellen/,
    }),
  ).toHaveCount(0);

  await page.route("**/api/conversations/" + ROOM_ID + "/changes**", (route) =>
    route.fulfill({ status: 404, json: { code: "conversation_not_found" } }),
  );
  await expect(page.getByText(/Dieses Gespräch gibt es nicht/)).toBeVisible({
    timeout: 12000,
  });
  await expect(page.getByText("Beitrag 2 mit")).toHaveCount(0);
  await expect(page.getByText(TITLE)).toHaveCount(0);
});

test("Privater Urheber kann schreiben, nach Kontowechsel bleibt kein alter Raum", async ({
  page,
}) => {
  await mockApiResponses(page, { auth: OWNER });
  await serveRoom(page, {
    conversation: room({
      conversation_type: "node",
      node_id: "n1",
      node_access: "private_author",
    }),
    messages: [contribution(1)],
  });
  await page.goto(`/gespraeche?id=${ROOM_ID}`);
  await expect(page.getByText(/Nur du kannst hier schreiben/)).toBeVisible();
  await page.getByLabel("Neuer Beitrag").fill("Mein eigener Entwurf");
  await page.getByRole("button", { name: TITLE }).click();
  await expect(
    page.getByRole("button", { name: "Sachantrag stellen" }),
  ).toHaveCount(0);
  await page.route("**/api/conversations/" + ROOM_ID, (route) =>
    route.fulfill({ status: 404, json: { code: "conversation_not_found" } }),
  );
  await page.route("**/api/auth/me", (route) =>
    route.fulfill({ json: { ...OWNER, account_id: "e2e-other" } }),
  );
  await page.evaluate(() =>
    (
      window as unknown as {
        __commonthingE2ERecheckAuth: () => Promise<unknown>;
      }
    ).__commonthingE2ERecheckAuth(),
  );
  await expect(page.getByText(/Dieses Gespräch gibt es nicht/)).toBeVisible();
  await expect(page.getByText("Beitrag 1 mit")).toHaveCount(0);
  await expect(page.getByLabel("Neuer Beitrag")).toHaveCount(0);
});

test("Fehlende Auskunft am aktiven Knoten verspricht kein Schreibrecht", async ({
  page,
}) => {
  await mockApiResponses(page, { auth: OWNER });
  await serveRoom(page, {
    conversation: room({ conversation_type: "node", node_id: "n1" }),
    messages: [],
  });
  await page.goto(`/gespraeche?id=${ROOM_ID}`);
  await expect(page.getByText(/Schreibrecht unklar/)).toBeVisible();
  await expect(page.getByLabel("Neuer Beitrag")).toHaveCount(0);
  await expect(page.getByText(/Ein kurzer Gedanke/)).toHaveCount(0);
});

test("Ein archiviertes Gespräch bleibt lesbar, nimmt aber nichts mehr an", async ({
  page,
}) => {
  await mockApiResponses(page, { auth: OWNER });
  await serveRoom(page, {
    conversation: room({
      conversation_type: "node",
      lifecycle_state: "archived",
      created_by_account_id: null,
    }),
    messages: [contribution(2)],
  });
  await page.goto(`/gespraeche?id=${ROOM_ID}`);
  await expect(page.getByText("Beitrag 2 mit")).toBeVisible();
  await expect(page.getByLabel("Neuer Beitrag")).toHaveCount(0);
  await page.getByRole("button", { name: /^Aktionen/ }).click();
  await expect(page.getByRole("button", { name: "Bearbeiten" })).toHaveCount(0);

  // Removing stays possible, so a failed attempt has to be visible here too.
  await page.getByRole("button", { name: "Entfernen", exact: true }).click();
  await page.getByRole("button", { name: "Beitrag entfernen" }).click();
  await expect(page.getByRole("alert")).toBeVisible();
  await expect(page.getByText("Beitrag 2 mit")).toBeVisible();
});

test("Der Karteneintrag zeigt sein Gespräch und verbundene eigenständige Räume", async ({
  page,
}) => {
  await mockApiResponses(page, { auth: OWNER });
  let visibility = "private";
  await page.route("**/api/proposals**", (route) =>
    route.fulfill({ json: [] }),
  );
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.route("**/api/direct-conversations", (route) =>
    route.fulfill({ json: { items: [] } }),
  );
  await page.route("**/api/personal-events", (route) =>
    route.fulfill({ json: { items: [], unread_count: 0 } }),
  );
  await page.route(/\/api\/nodes\/[^/?]+$/, (route) => {
    const id = new URL(route.request().url()).pathname.split("/").pop();
    return route.fulfill({
      json: {
        id,
        title: "Werkstatt",
        kind: "resource",
        created_by_account_id: OWNER.account_id,
        search_visibility: visibility,
      },
    });
  });
  await page.route("**/api/circles/me", (route) => route.fulfill({ json: [] }));
  await page.route("**/api/nodes/*/audience", (route) => {
    const request = route.request();
    if (request.method() === "PUT") visibility = request.postDataJSON().scope;
    return route.fulfill({
      json: {
        node_id: new URL(request.url()).pathname.split("/").at(-2),
        scope: visibility,
        circle_ids: [],
      },
    });
  });
  await serveRoom(page, {
    conversation: room(),
    messages: [1, 2, 3, 4].map(contribution),
  });
  await page.route("**/api/nodes/*/conversation", (route) =>
    route.fulfill({
      json: { ...room(), id: "b1a6c9b1-8c4f-4e6b-a02a-2c9d6a5b6c3a" },
    }),
  );
  await page.route("**/api/conversations/b1a6c9b1-*/messages**", (route) =>
    route.fulfill({
      json: {
        items: [1, 2, 3, 4].map(contribution),
        page: { limit: 50, next_cursor: null, has_more: false },
      },
    }),
  );
  await page.goto("/map");
  const marker = page.locator(".map-marker:not(.marker-account)").first();
  await marker.focus();
  await page.keyboard.press("Enter");
  const panel = page.getByTestId("context-panel");
  await panel.getByRole("tab", { name: "Gespräch" }).click();
  const preview = panel.getByTestId("conversation-preview");
  await expect(
    preview
      .getByRole("list", { name: "Neueste Beiträge" })
      .getByRole("listitem"),
  ).toHaveCount(3);
  await expect(preview.getByRole("textbox")).toHaveCount(0);
  await expect(preview.getByRole("link", { name: TITLE })).toHaveAttribute(
    "href",
    `/gespraeche?id=${ROOM_ID}`,
  );
  const outer = (await panel.boundingBox())!;
  const open = (await preview
    .getByRole("link", { name: "Gespräch öffnen" })
    .boundingBox())!;
  expect(open.x + open.width).toBeLessThanOrEqual(outer.x + outer.width);

  const create = preview.getByRole("link", { name: /Weiteres Gespräch/ });
  await expect(create).toHaveCount(0);
  await expect(preview.locator('a[href*="knoten="]')).toHaveCount(0);
  for (const scope of ["public", "private", "public"]) {
    await panel.getByRole("tab", { name: "Bearbeiten" }).click();
    await panel.getByLabel("Wer darf diesen Knoten lesen?").selectOption(scope);
    await panel.getByRole("button", { name: "Sichtbarkeit speichern" }).click();
    await expect(panel.getByText("Sichtbarkeit gespeichert.")).toBeVisible();
    await panel.getByRole("tab", { name: "Gespräch" }).click();
    await expect(
      preview.getByRole("link", { name: "Gespräch öffnen" }),
    ).toBeVisible();
    await expect(create).toHaveCount(scope === "public" ? 1 : 0);
    await panel.getByRole("tab", { name: "Anträge" }).click();
    if (scope === "private")
      await expect(
        panel.getByText(/nur auf öffentliche Einträge/),
      ).toBeVisible();
    await expect(
      panel.getByText("Sachantrag stellen", { exact: true }),
    ).toHaveCount(scope === "public" ? 1 : 0);
    await panel.getByRole("tab", { name: "Gespräch" }).click();
  }
  expect(errors).toEqual([]);
  await create.click();
  await expect(page.getByTestId("new-conversation-page")).toBeVisible();
  await expect(page).toHaveURL(/neu=1&knoten=/);
});

test("Ein Entwurf übersteht Zurück und Neuladen samt Schlüssel, bis er gesendet ist", async ({
  page,
}) => {
  await mockApiResponses(page, { auth: OWNER });
  await serveRoom(page, {
    conversation: room(),
    messages: [contribution(1), contribution(2)],
  });
  const sent: { key: string; body: unknown }[] = [];
  await page.route(`**/api/conversations/${ROOM_ID}/messages`, (route) => {
    if (route.request().method() !== "POST") return route.fallback();
    sent.push({
      key: route.request().headers()["idempotency-key"] ?? "",
      body: route.request().postDataJSON(),
    });
    if (sent.length === 1) return route.abort("connectionreset");
    return route.fulfill({
      status: 201,
      contentType: "application/json",
      body: JSON.stringify(contribution(3)),
    });
  });
  const draft = page.locator("#room-draft");
  const send = page.getByRole("button", { name: "Beitrag veröffentlichen" });

  await page.goto(`/gespraeche?id=${ROOM_ID}`);
  const other = page.locator(`#beitrag-${contribution(1).id}`);
  await other.getByRole("button", { name: /^Aktionen/ }).click();
  await other.getByRole("button", { name: "Einwand erheben" }).click();
  await draft.fill("Das sehe ich anders.");
  await send.click();
  await expect(page.getByRole("alert")).toContainText("bleibt erhalten");

  await page.getByRole("button", { name: "Zurück" }).click();
  await expect(page.getByTestId("conversations-page")).toBeVisible();
  await page.goto(`/gespraeche?id=${ROOM_ID}`);
  await expect(draft).toHaveValue("Das sehe ich anders.");
  await expect(page.locator(".target")).toContainText("Einwand gegen Jonas");
  await expect(page.locator(".target")).toContainText("Beitrag 1 mit");

  await send.click();
  await expect(draft).toHaveValue("");
  expect(sent[1]).toEqual(sent[0]);
  await page.reload();
  await expect(draft).toHaveValue("");
});

test("Ein noch nicht begonnenes Gespräch übersteht das Neuladen", async ({
  page,
}) => {
  await mockApiResponses(page, { auth: OWNER });
  await serveRoom(page, { conversation: room(), messages: [] });
  await page.goto("/gespraeche?neu=1");
  await page.getByLabel("Worum geht es?").fill(TITLE);
  await page.getByLabel(/^Dein erster Beitrag/).fill("Ein langer Anfang");
  await page.reload();
  await expect(page.getByLabel("Worum geht es?")).toHaveValue(TITLE);
  await expect(page.getByLabel(/^Dein erster Beitrag/)).toHaveValue(
    "Ein langer Anfang",
  );
  await page.getByRole("button", { name: "Beginnen", exact: true }).click();
  await expect(page.getByTestId("conversation-room")).toBeVisible();
  await page.goto("/gespraeche?neu=1");
  await expect(page.getByLabel("Worum geht es?")).toHaveValue("");
});

test("Ein Entwurf bleibt zum Kopieren, wenn das Gespräch inzwischen geschlossen ist", async ({
  page,
}) => {
  await mockApiResponses(page, { auth: OWNER });
  const state = { conversation: room(), messages: [contribution(1)] };
  await serveRoom(page, state);
  await page.goto(`/gespraeche?id=${ROOM_ID}`);
  await page.locator("#room-draft").fill("Zu spät");
  state.conversation = room({ lifecycle_state: "archived" });
  await page.reload();
  await expect(
    page.getByLabel("Ungesendeter Entwurf zum Kopieren"),
  ).toHaveValue("Zu spät");
});

test("Der Hinweis auf eine neue Version verdeckt Zurück nicht", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await mockApiResponses(page, { auth: OWNER });
  await serveRoom(page, { conversation: room(), messages: [contribution(1)] });
  await page.route("**/_app/version.json", (route) =>
    route.fulfill({ json: { version: "neuer" } }),
  );
  await page.goto(`/gespraeche?id=${ROOM_ID}`);
  await expect(
    page.getByText("Eine neue Version ist verfügbar."),
  ).toBeVisible();
  await page.getByRole("button", { name: "Zurück" }).click({ timeout: 5_000 });
  await expect(page.getByTestId("conversations-page")).toBeVisible();
});

test("Eine späte Antwort löscht keinen inzwischen neu geschriebenen Entwurf", async ({
  page,
}) => {
  await mockApiResponses(page, { auth: OWNER });
  await serveRoom(page, { conversation: room(), messages: [contribution(1)] });
  let answer = () => {};
  const answered = new Promise<void>((resolve) => (answer = resolve));
  await page.route(
    `**/api/conversations/${ROOM_ID}/messages`,
    async (route) => {
      if (route.request().method() !== "POST") return route.fallback();
      await answered;
      await route.fulfill({ status: 201, json: contribution(2) });
    },
  );
  const draft = page.locator("#room-draft");

  await page.goto("/gespraeche");
  await page
    .getByRole("link", { name: new RegExp(TITLE.slice(0, 20)) })
    .click();
  await draft.fill("Erster Gedanke");
  await page.getByRole("button", { name: "Beitrag veröffentlichen" }).click();
  await page.getByRole("button", { name: "Zurück" }).click();
  await page
    .getByRole("link", { name: new RegExp(TITLE.slice(0, 20)) })
    .click();
  await expect(draft).toHaveValue("Erster Gedanke");
  await draft.fill("Etwas Neues");
  const response = page.waitForResponse(
    (candidate) => candidate.request().method() === "POST",
  );
  answer();
  await (await response).finished();
  await page.waitForTimeout(300);
  await page.reload();
  await expect(draft).toHaveValue("Etwas Neues");
});

test("Ein Kontowechsel übernimmt keinen fremden Entwurf", async ({ page }) => {
  await mockApiResponses(page, { auth: OWNER });
  await serveRoom(page, { conversation: room(), messages: [] });
  await page.goto("/gespraeche?neu=1");
  const title = page.getByLabel("Worum geht es?");
  await title.fill("Nur für mich");
  await page.route("**/api/auth/me", (route) =>
    route.fulfill({ json: { ...OWNER, account_id: "e2e-other" } }),
  );
  await page.evaluate(() =>
    (
      window as unknown as {
        __commonthingE2ERecheckAuth: () => Promise<unknown>;
      }
    ).__commonthingE2ERecheckAuth(),
  );
  await expect(title).toHaveValue("");
  await page.reload();
  await expect(title).toHaveValue("");
  expect(
    await page.evaluate(() => JSON.stringify({ ...sessionStorage })),
  ).not.toContain("Nur für mich");
});

test("Eine Umbenennung steht im Raum dort, wo sie geschah", async ({
  page,
}) => {
  await mockApiResponses(page, { auth: OWNER });
  await serveRoom(page, {
    conversation: room({
      title_changes: [
        {
          changed_at: "2026-12-20T10:01:30.000001Z",
          previous_title: "Reparaturcafé",
          moderated: false,
        },
        {
          changed_at: "2026-12-20T10:05:00Z",
          previous_title: null,
          moderated: true,
        },
      ],
    }),
    messages: [contribution(1), contribution(2)],
  });
  await page.goto(`/gespraeche?id=${ROOM_ID}`);
  const lines = page.getByRole("log").getByRole("listitem");
  await expect(
    lines.filter({ hasText: /Beitrag \d mit|Titel geändert/ }),
  ).toHaveText([
    /Beitrag 1 mit/,
    /Bis hierhin hieß das Gespräch „Reparaturcafé“/,
    /Beitrag 2 mit/,
    /Die Administration hat den Titel geändert/,
  ]);

  await page.getByRole("button", { name: TITLE }).click();
  await page
    .getByRole("button", { name: "Titel und Verbindung ändern" })
    .click();
  await expect(
    page.getByText("Der bisherige Titel bleibt deshalb im Gespräch sichtbar."),
  ).toBeVisible();
});
