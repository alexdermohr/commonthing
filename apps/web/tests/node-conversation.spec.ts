import {
  expect,
  test,
  type Locator,
  type Page,
  type Route,
} from "@playwright/test";
import { countAspects, PLAIN } from "./fixtures/conversationMessages";
import { mockApiResponses } from "./fixtures/mockApi";

const CONVERSATION_ID = "d3a6c9b1-8c4f-4e6b-a02a-2c9d6a5b6c3a";

interface MockMessage {
  id: string;
  conversation_id: string;
  author_account_id: string | null;
  author_title: string;
  content: string | null;
  created_at: string;
  updated_at: string;
  deleted_at: string | null;
}

async function openFirstNodeConversation(page: Page) {
  await page.goto("/map");
  await page.waitForSelector(".map-marker");
  const marker = page.locator(".map-marker:not(.marker-account)").first();
  await marker.focus();
  await expect(marker).toBeFocused();
  await page.keyboard.press("Enter");
  const panel = page.getByTestId("context-panel");
  await expect(panel).toBeVisible();
  await panel.getByRole("tab", { name: "Gespräch" }).click();
  await panel
    .getByRole("link", { name: /^Gespräch (öffnen|beginnen)$/ })
    .click();
  const room = page.getByTestId("conversation-room");
  await expect(room).toBeVisible();
  await expect(page).toHaveURL(
    new RegExp(`/gespraeche\\?id=${CONVERSATION_ID}$`),
  );
  return room;
}

async function openActions(room: Locator) {
  await room.getByRole("button", { name: /^Aktionen für Beitrag/ }).click();
}

async function installConversationApi(
  page: Page,
  messages: MockMessage[],
  options: {
    failFirstCreate?: boolean;
    delayFirstPoll?: boolean;
    authorAccountId?: string;
    authorTitle?: string;
  } = {},
) {
  let listRequests = 0;
  let createAttempts = 0;
  let deleteRequests = 0;
  const idempotencyKeys: string[] = [];
  let releaseDelayedList: (() => void) | null = null;
  let delayedListStarted = false;

  await page.route("**/api/**", async (route: Route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    const method = request.method();

    if (
      (/^\/api\/nodes\/[^/]+\/conversation$/.test(path) ||
        path === `/api/conversations/${CONVERSATION_ID}`) &&
      method === "GET"
    ) {
      return route.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          id: CONVERSATION_ID,
          conversation_type: "node",
          node_id: "fake-id",
          node_access: "public",
          title: "Fahrradwerkstatt",
          lifecycle_state: "active",
          visibility: "public",
          created_at: "2026-07-19T10:00:00Z",
          updated_at: "2026-07-19T10:00:00Z",
          deleted_at: null,
        }),
      });
    }

    const changes = path === `/api/conversations/${CONVERSATION_ID}/changes`;
    if (
      (changes || path === `/api/conversations/${CONVERSATION_ID}/messages`) &&
      method === "GET"
    ) {
      listRequests += 1;
      const snapshot = messages.map((message) => ({ ...PLAIN, ...message }));
      // The panel preview and the opened room each ask once before the first poll.
      if (options.delayFirstPoll && listRequests === 3) {
        delayedListStarted = true;
        await new Promise<void>((resolve) => {
          releaseDelayedList = resolve;
        });
      }
      return route.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          items: snapshot,
          aspects: countAspects(snapshot),
          ...(changes
            ? { next_since: "stand", has_more: false }
            : {
                page: { limit: 50, next_cursor: null, has_more: false },
                change_cursor: "stand",
              }),
        }),
      });
    }

    if (
      path === `/api/conversations/${CONVERSATION_ID}/messages` &&
      method === "POST"
    ) {
      createAttempts += 1;
      idempotencyKeys.push(request.headers()["idempotency-key"] ?? "");
      if (options.failFirstCreate && createAttempts === 1) {
        return route.fulfill({
          status: 503,
          contentType: "application/json",
          body: JSON.stringify({
            code: "conversation_store_unavailable",
            message: "unavailable",
          }),
        });
      }
      const content = (request.postDataJSON() as { content: string }).content;
      const now = "2026-07-19T10:01:00Z";
      const created: MockMessage = {
        id: "e4a7d0c2-9d5a-4f7c-b13a-3d0e7a6c7d4a",
        conversation_id: CONVERSATION_ID,
        author_account_id: options.authorAccountId ?? "e2e-weber",
        author_title: options.authorTitle ?? "Eigene Garnrolle",
        content,
        created_at: now,
        updated_at: now,
        deleted_at: null,
      };
      messages.push(created);
      return route.fulfill({
        status: 201,
        contentType: "application/json",
        body: JSON.stringify({ ...PLAIN, ...created }),
      });
    }

    const messageMatch = path.match(
      new RegExp(`^/api/conversations/${CONVERSATION_ID}/messages/([^/]+)$`),
    );
    if (messageMatch && (method === "PATCH" || method === "DELETE")) {
      const message = messages.find((item) => item.id === messageMatch[1]);
      if (!message) return route.fulfill({ status: 404 });
      expect(request.headers()["if-match"]).toBe(`"${message.updated_at}"`);
      if (method === "PATCH") {
        message.content = (
          request.postDataJSON() as { content: string }
        ).content;
        message.updated_at = "2026-07-19T10:02:00Z";
      } else {
        deleteRequests += 1;
        message.content = null;
        message.updated_at = "2026-07-19T10:03:00Z";
        message.deleted_at = message.updated_at;
      }
      return route.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({ ...PLAIN, ...message }),
      });
    }

    return route.fallback();
  });

  return {
    listRequestCount: () => listRequests,
    deleteRequestCount: () => deleteRequests,
    delayedListHasStarted: () => delayedListStarted,
    releaseDelayedList: () => releaseDelayedList?.(),
    idempotencyKeys,
  };
}

test("Gast veröffentlicht, bearbeitet und entfernt den eigenen Gesprächsbeitrag", async ({
  page,
}) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: "e2e-gast", role: "gast" },
  });
  await installConversationApi(page, [], {
    authorAccountId: "e2e-gast",
    authorTitle: "Gastgarnrolle",
  });

  const room = await openFirstNodeConversation(page);
  await expect(room.getByText(/noch nichts geschrieben/)).toBeVisible();
  const draft = room.getByLabel("Neuer Beitrag");
  await expect(draft).toBeVisible();
  await draft.fill("Gastbeitrag");
  await room.getByRole("button", { name: "Beitrag veröffentlichen" }).click();
  await expect(room.getByText("Gastbeitrag")).toBeVisible();

  const log = room.getByRole("log", { name: "Gesprächsbeiträge" });
  await openActions(room);
  await log.getByRole("button", { name: "Bearbeiten" }).click();
  await room
    .getByLabel("Beitrag bearbeiten")
    .fill("Überarbeiteter Gastbeitrag");
  await room.getByRole("button", { name: "Änderung speichern" }).click();
  await expect(room.getByText("Überarbeiteter Gastbeitrag")).toBeVisible();

  await openActions(room);
  await log.getByRole("button", { name: "Entfernen" }).click();
  const confirmation = page.getByRole("alertdialog", {
    name: "Beitrag entfernen",
  });
  await expect(confirmation).toBeVisible();
  await confirmation.getByRole("button", { name: "Beitrag entfernen" }).click();
  await expect(
    room.getByText("Beitrag entfernt.", { exact: true }),
  ).toBeVisible();
});

test("Löschdialog bewahrt den Beitrag bei Escape und Abbrechen und gibt den Fokus zurück", async ({
  page,
}) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: "e2e-weber", role: "weber" },
  });
  const api = await installConversationApi(page, [
    {
      id: "f4a7d0c2-9d5a-4f7c-b13a-3d0e7a6c7d4b",
      conversation_id: CONVERSATION_ID,
      author_account_id: "e2e-weber",
      author_title: "Eigene Garnrolle",
      content: "Bewahrter Beitrag",
      created_at: "2026-07-19T10:00:00Z",
      updated_at: "2026-07-19T10:00:00Z",
      deleted_at: null,
    },
  ]);
  const room = await openFirstNodeConversation(page);
  const removeButton = room.getByRole("button", {
    name: "Entfernen",
    exact: true,
  });
  const dialog = page.getByRole("alertdialog", { name: "Beitrag entfernen" });

  await openActions(room);
  await removeButton.click();
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole("button", { name: "Abbrechen" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(dialog).not.toBeVisible();
  await expect(removeButton).toBeFocused();

  await removeButton.click();
  await dialog.getByRole("button", { name: "Abbrechen" }).click();
  await expect(dialog).not.toBeVisible();
  await expect(removeButton).toBeFocused();
  await expect(room.getByText("Bewahrter Beitrag")).toBeVisible();
  expect(api.deleteRequestCount()).toBe(0);
});

test("Eine gelöschte Autorzuordnung verleiht Anonymen keine Eigentümeraktionen", async ({
  page,
}) => {
  await mockApiResponses(page, {
    auth: { authenticated: false, role: "gast" },
  });
  await installConversationApi(page, [
    {
      id: "d4a7d0c2-9d5a-4f7c-b13a-3d0e7a6c7d4b",
      conversation_id: CONVERSATION_ID,
      author_account_id: null,
      author_title: "Ehemalige Garnrolle",
      content: "Historischer Beitrag",
      created_at: "2026-07-19T10:00:00Z",
      updated_at: "2026-07-19T10:00:00Z",
      deleted_at: null,
    },
  ]);

  const room = await openFirstNodeConversation(page);
  await expect(room.getByText("Historischer Beitrag")).toBeVisible();
  await expect(room.getByRole("button", { name: /Aktionen/ })).toHaveCount(0);
  await expect(room.getByLabel("Neuer Beitrag")).toHaveCount(0);
  await expect(room.getByRole("link", { name: "Melde dich an" })).toBeVisible();
});

test("Weber behält Entwürfe, bearbeitet eigene Beiträge und tombstoned sie", async ({
  page,
}) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: "e2e-weber", role: "weber" },
  });
  const api = await installConversationApi(page, [], {
    failFirstCreate: true,
  });
  const room = await openFirstNodeConversation(page);
  const draft = room.getByLabel("Neuer Beitrag");
  await draft.fill("Mein Gesprächsentwurf");

  await room.getByRole("button", { name: "Beitrag veröffentlichen" }).click();
  await expect(draft).toHaveValue("Mein Gesprächsentwurf");
  await expect(room.getByText(/Entwurf bleibt erhalten/)).toBeVisible();

  await room.getByRole("button", { name: "Beitrag veröffentlichen" }).click();
  await expect(room.getByText("Mein Gesprächsentwurf")).toBeVisible();
  expect(api.idempotencyKeys).toHaveLength(2);
  expect(api.idempotencyKeys[0]).toBe(api.idempotencyKeys[1]);

  const messageList = room.getByRole("log", { name: "Gesprächsbeiträge" });
  await openActions(room);
  await messageList.getByRole("button", { name: "Bearbeiten" }).click();
  await room.getByLabel("Beitrag bearbeiten").fill("Überarbeiteter Beitrag");
  await room.getByRole("button", { name: "Änderung speichern" }).click();
  await expect(room.getByText("Überarbeiteter Beitrag")).toBeVisible();

  await openActions(room);
  await messageList.getByRole("button", { name: "Entfernen" }).click();
  const confirmation = page.getByRole("alertdialog", {
    name: "Beitrag entfernen",
  });
  await expect(confirmation).toBeVisible();
  await confirmation.getByRole("button", { name: "Beitrag entfernen" }).click();
  await expect(
    room.getByText("Beitrag entfernt.", { exact: true }),
  ).toBeVisible();
  await expect(room.getByText("Überarbeiteter Beitrag")).toHaveCount(0);
});

test("Ein geänderter Entwurf beginnt nach unklarem Fehler eine neue idempotente Operation", async ({
  page,
}) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: "e2e-weber", role: "weber" },
  });
  const api = await installConversationApi(page, [], {
    failFirstCreate: true,
  });
  const room = await openFirstNodeConversation(page);
  const draft = room.getByLabel("Neuer Beitrag");
  await draft.fill("Erster Entwurf");
  await room.getByRole("button", { name: "Beitrag veröffentlichen" }).click();
  await expect(room.getByText(/Entwurf bleibt erhalten/)).toBeVisible();

  await draft.fill("Geänderter Entwurf");
  await room.getByRole("button", { name: "Beitrag veröffentlichen" }).click();
  await expect(room.getByText("Geänderter Entwurf")).toBeVisible();
  expect(api.idempotencyKeys).toHaveLength(2);
  expect(api.idempotencyKeys[0]).not.toBe(api.idempotencyKeys[1]);
});

test("Eine verspätete Polling-Antwort überschreibt keinen gerade veröffentlichten Beitrag", async ({
  page,
}) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: "e2e-weber", role: "weber" },
  });
  const api = await installConversationApi(page, [], {
    delayFirstPoll: true,
  });
  const room = await openFirstNodeConversation(page);
  await expect(room.getByText(/noch nichts geschrieben/)).toBeVisible();

  await expect.poll(api.delayedListHasStarted, { timeout: 7_000 }).toBe(true);
  await room.getByLabel("Neuer Beitrag").fill("Neuer Stand");
  await room.getByRole("button", { name: "Beitrag veröffentlichen" }).click();
  await expect(room.getByText("Neuer Stand")).toBeVisible();

  api.releaseDelayedList();
  await page.waitForTimeout(250);
  await expect(room.getByText("Neuer Stand")).toBeVisible();
});

test("Polling läuft nur im sichtbaren Gesprächsraum", async ({ page }) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: "e2e-weber", role: "weber" },
  });
  const api = await installConversationApi(page, []);
  const room = await openFirstNodeConversation(page);
  await expect(room.getByText(/noch nichts geschrieben/)).toBeVisible();
  const visibleCount = api.listRequestCount();

  await page.evaluate(() => {
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      value: "hidden",
    });
    document.dispatchEvent(new Event("visibilitychange"));
  });
  await page.waitForTimeout(5_300);
  expect(api.listRequestCount()).toBe(visibleCount);

  await page.evaluate(() => {
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      value: "visible",
    });
    document.dispatchEvent(new Event("visibilitychange"));
  });
  await expect.poll(api.listRequestCount).toBeGreaterThan(visibleCount);
  await room.getByRole("button", { name: "Zurück" }).click();
  await expect(page).toHaveURL(/\/map/);
  const inactiveCount = api.listRequestCount();
  await page.waitForTimeout(5_300);
  expect(api.listRequestCount()).toBe(inactiveCount);
});
