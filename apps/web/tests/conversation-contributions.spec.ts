import { expect, test, type Page, type Route } from "@playwright/test";
import type { ConversationMessage } from "../src/lib/api/nodeConversation";
import { countAspects, PLAIN } from "./fixtures/conversationMessages";
import { mockApiResponses } from "./fixtures/mockApi";

const ROOM_ID = "c1a6c9b1-8c4f-4e6b-a02a-2c9d6a5b6c3a";
const ROOM = `/gespraeche?id=${ROOM_ID}`;
const BASE = `/api/conversations/${ROOM_ID}`;

const idOf = (index: number) =>
  `a0000000-0000-4000-8000-${String(index).padStart(12, "0")}`;

function contribution(
  index: number,
  overrides: Partial<ConversationMessage> = {},
): ConversationMessage {
  const time = new Date(Date.UTC(2026, 11, 20, 10, index)).toISOString();
  return {
    id: idOf(index),
    conversation_id: ROOM_ID,
    author_account_id: index % 2 ? "e2e-other" : "e2e-weber",
    author_title: index % 2 ? "Jonas" : "Mira",
    content: `Beitrag ${index} zum Reparieren.`,
    created_at: time,
    updated_at: time,
    deleted_at: null,
    ...PLAIN,
    ...overrides,
  };
}

/** A room that keeps versions and reports only what changed since a position. */
class Room {
  changes: ConversationMessage[] = [];
  revisions: { revision: number; content: string; created_at: string }[] = [];
  posts: { key: string; body: Record<string, unknown> }[] = [];
  since: string[] = [];
  pages = 0;
  failNextPost = false;
  expired = false;
  /** Keeps the next older page on its way until the test lets it arrive. */
  hold: Promise<void> | null = null;
  /** The same for the answer to a new contribution that is already stored. */
  holdPost: Promise<void> | null = null;

  constructor(
    public messages: ConversationMessage[],
    private pageSize = 50,
  ) {}

  /** What another person does while the room is open. */
  report(message: ConversationMessage) {
    this.messages = this.messages
      .filter(({ id }) => id !== message.id)
      .concat(message)
      .sort((left, right) => left.created_at.localeCompare(right.created_at));
    this.changes.push(message);
  }

  async serve(page: Page) {
    await page.route(`**${BASE}**`, (route) => this.answer(route));
  }

  private async answer(route: Route) {
    const request = route.request();
    const url = new URL(request.url());
    const method = request.method();
    const json = (body: unknown, status = 200) =>
      route.fulfill({ status, json: body });
    const aspects = countAspects(this.messages);
    const position = String(this.changes.length);

    if (url.pathname === BASE)
      return json({
        id: ROOM_ID,
        conversation_type: "standalone",
        node_id: null,
        title: "Wie verändert Reparieren eine Nachbarschaft?",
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
      });

    if (url.pathname === `${BASE}/changes`) {
      const since = url.searchParams.get("since") ?? "";
      this.since.push(since);
      if (this.expired) {
        this.expired = false;
        return json({ code: "change_cursor_expired", message: "" }, 410);
      }
      return json({
        items: this.changes.slice(Number(since)),
        next_since: position,
        has_more: false,
        aspects,
      });
    }

    if (url.pathname === `${BASE}/messages` && method === "GET") {
      this.pages += 1;
      const aspect = url.searchParams.get("aspect");
      const visible = this.messages.filter(
        (message) =>
          !aspect ||
          (aspect === "einwand"
            ? message.references.some(({ kind }) => kind === "wendet_ein_gegen")
            : message.purpose === aspect),
      );
      const end = Number(url.searchParams.get("cursor") ?? visible.length);
      const start = Math.max(0, end - this.pageSize);
      const page = {
        items: visible.slice(start, end),
        page: {
          limit: this.pageSize,
          next_cursor: start ? String(start) : null,
          has_more: start > 0,
        },
        change_cursor: position,
        aspects,
      };
      if (end < visible.length) {
        await this.hold;
        this.hold = null;
      }
      return json(page);
    }

    if (url.pathname === `${BASE}/messages`) {
      const body = request.postDataJSON();
      this.posts.push({ key: request.headers()["idempotency-key"], body });
      if (this.failNextPost) {
        this.failNextPost = false;
        return route.abort("connectionreset");
      }
      const message = contribution(40, {
        content: body.content,
        purpose: body.purpose ?? null,
        references: (body.references ?? []).map(
          (reference: { message_id: string; kind: "verweist_auf" }) => {
            const target = this.messages.find(
              ({ id }) => id === reference.message_id,
            )!;
            return {
              ...reference,
              state: "current",
              author_title: target.author_title,
              excerpt: target.content,
            };
          },
        ),
      });
      this.report(message);
      await this.holdPost;
      return json(message, 201);
    }

    const [, id, history] =
      url.pathname.match(/\/messages\/([^/]+)(\/revisions)?$/) ?? [];
    const message = this.messages.find((item) => item.id === id)!;
    if (history) return json({ items: this.revisions, message });
    expect(request.headers()["if-match"]).toBe(`"${message.updated_at}"`);
    const now = new Date(Date.parse(message.updated_at) + 60_000).toISOString();
    const body = method === "PATCH" ? request.postDataJSON() : {};
    if (body.content)
      this.revisions.push({
        revision: message.revision,
        content: message.content!,
        created_at: message.created_at,
      });
    const next: ConversationMessage =
      method === "DELETE"
        ? {
            ...message,
            ...PLAIN,
            content: null,
            deleted_at: now,
            updated_at: now,
            removed_by: "author",
          }
        : {
            ...message,
            ...body,
            updated_at: now,
            ...(body.content
              ? { revision: message.revision + 1, revised_at: now }
              : {}),
          };
    this.report(next);
    return json(next);
  }
}

async function open(page: Page, room: Room, path = ROOM) {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: "e2e-weber", role: "weber" },
  });
  await room.serve(page);
  await page.goto(path);
}

const entry = (page: Page, index: number) =>
  page.locator(`[id="beitrag-${idOf(index)}"]`);
const draft = (page: Page) => page.getByLabel("Neuer Beitrag");
const send = (page: Page) =>
  page.getByRole("button", { name: "Beitrag veröffentlichen" }).click();

async function openActions(page: Page, index: number) {
  await entry(page, index)
    .getByRole("button", { name: /^Aktionen/ })
    .click();
}

test("Ein Einwand meint die gelesene Fassung und folgt Änderung und Entfernung", async ({
  page,
}) => {
  const room = new Room([contribution(1), contribution(2)]);
  await open(page, room);
  const views = page.getByRole("group", { name: "Ansicht des Gesprächs" });
  await expect(entry(page, 1)).toBeVisible();
  await expect(views).toHaveCount(0);

  await openActions(page, 1);
  await page.getByRole("button", { name: "Einwand erheben" }).click();
  await expect(draft(page)).toBeFocused();
  await expect(page.getByText("Einwand gegen Jonas")).toBeVisible();
  await draft(page).fill("Das gilt nicht überall.");
  await send(page);

  const objection = entry(page, 40);
  await expect(objection).toContainText("Einwand gegen Jonas");
  await expect(objection).toContainText("Beitrag 1 zum Reparieren.");
  // The log keeps its list: each contribution stays an item of it.
  await expect(
    page.getByRole("log").getByRole("list").getByRole("listitem").first(),
  ).toBeVisible();
  expect(room.posts[0].body).toEqual({
    content: "Das gilt nicht überall.",
    references: [
      { kind: "wendet_ein_gegen", message_id: idOf(1), revision: 1 },
    ],
  });

  // The author reacts; the objection keeps showing what it was about.
  room.report(
    contribution(1, {
      content: "Beitrag 1, vorsichtiger.",
      revision: 2,
      revised_at: "2026-12-20T12:00:00Z",
      updated_at: "2026-12-20T12:00:00Z",
    }),
  );
  await expect(objection).toContainText("seitdem geändert", { timeout: 8_000 });
  await expect(objection).toContainText("Beitrag 1 zum Reparieren.");

  await views.getByRole("button", { name: "Einwände 1" }).click();
  await expect(entry(page, 2)).toHaveCount(0);
  await objection
    .getByRole("button", { name: "Zum Beitrag von Jonas" })
    .click();
  await expect(entry(page, 1)).toBeFocused();
  await expect(entry(page, 2)).toBeVisible();

  room.report(
    contribution(1, {
      content: null,
      deleted_at: "2026-12-20T13:00:00Z",
      updated_at: "2026-12-20T13:00:00Z",
      removed_by: "administration",
    }),
  );
  await expect(entry(page, 1)).toContainText(
    "Beitrag durch die Administration entfernt.",
    { timeout: 8_000 },
  );
  await expect(objection).toContainText("Der Beitrag wurde entfernt.");
  await expect(page.getByText("Beitrag 1 zum Reparieren.")).toHaveCount(0);
});

test("Ein entfernter Beitrag bleibt auch im offenen Bezug nicht lesbar", async ({
  page,
}) => {
  const room = new Room([contribution(1), contribution(2)]);
  await open(page, room);
  await openActions(page, 1);
  await entry(page, 1).getByRole("button", { name: "Antworten" }).click();
  await draft(page).fill("Mein Entwurf");
  await expect(page.locator(".target")).toContainText("Beitrag 1");

  room.report(
    contribution(1, {
      content: null,
      deleted_at: "2026-12-20T13:00:00Z",
      updated_at: "2026-12-20T13:00:00Z",
      removed_by: "author",
    }),
  );
  await expect(page.locator(".target")).toContainText(
    "Der Beitrag wurde entfernt.",
    { timeout: 8_000 },
  );
  await expect(page.getByText("Beitrag 1 zum Reparieren.")).toHaveCount(0);
  await expect(draft(page)).toHaveValue("Mein Entwurf");
});

test("Frühere Fassungen bleiben nachlesbar, und das steht vor dem Speichern da", async ({
  page,
}) => {
  await open(page, new Room([contribution(2)]));
  await openActions(page, 2);
  await page.getByRole("button", { name: "Bearbeiten" }).click();
  const editor = page.getByLabel("Beitrag bearbeiten");
  await expect(editor).toBeFocused();
  await expect(editor).toHaveAccessibleDescription(
    "Die bisherige Fassung bleibt für alle lesbar.",
  );
  await editor.fill("Genauer gesagt: Reparaturabende.");
  await page.getByRole("button", { name: "Änderung speichern" }).click();

  const message = entry(page, 2);
  await expect(message).toContainText("Genauer gesagt");
  await expect(
    message.getByRole("button", { name: /^Aktionen/ }),
  ).toBeFocused();
  await message.getByRole("button", { name: "bearbeitet" }).click();
  await expect(
    message.getByRole("list", { name: "Frühere Fassungen" }),
  ).toContainText("Beitrag 2 zum Reparieren.");
});

test("Wer bearbeitet, sieht eine inzwischen andernorts gespeicherte Fassung", async ({
  page,
}) => {
  const room = new Room([contribution(1), contribution(2)]);
  await open(page, room);
  await openActions(page, 2);
  await page.getByRole("button", { name: "Bearbeiten" }).click();
  await page.getByLabel("Beitrag bearbeiten").fill("Mein Entwurf.");

  room.report(
    contribution(2, {
      content: "Am Telefon ergänzt.",
      revision: 2,
      revised_at: "2026-12-20T13:00:00Z",
      updated_at: "2026-12-20T13:00:00Z",
    }),
  );
  await expect(entry(page, 2)).toContainText("Am Telefon ergänzt.", {
    timeout: 8_000,
  });
  await expect(page.getByLabel("Beitrag bearbeiten")).toHaveValue(
    "Mein Entwurf.",
  );
  await page.getByRole("button", { name: "Änderung speichern" }).click();
  await expect(entry(page, 2)).toContainText("Mein Entwurf.");
  await expect(entry(page, 2)).not.toContainText("Am Telefon ergänzt.");
});

test("Eine angefangene Änderung übersteht das Neuladen, bis sie gespeichert oder verworfen ist", async ({
  page,
}) => {
  const room = new Room([contribution(1), contribution(2)]);
  await open(page, room);
  const editor = page.getByLabel("Beitrag bearbeiten");
  const edit = async () => {
    await openActions(page, 2);
    await page.getByRole("button", { name: "Bearbeiten" }).click();
  };
  await edit();
  await editor.fill("Halb fertig");
  await page.reload();
  await expect(editor).toHaveValue("Halb fertig");

  await page.getByRole("button", { name: "Abbrechen" }).click();
  await page.reload();
  await expect(entry(page, 2)).toContainText("Beitrag 2 zum Reparieren.");
  await expect(editor).toHaveCount(0);

  await edit();
  await editor.fill("Ganz fertig");
  await page.reload();
  await page.getByRole("button", { name: "Änderung speichern" }).click();
  await expect(entry(page, 2)).toContainText("Ganz fertig");
  await expect(editor).toHaveCount(0);
  await page.reload();
  await expect(entry(page, 2)).toContainText("Ganz fertig");
  await expect(editor).toHaveCount(0);
});

test("Ein Beitrag lässt sich beim Schreiben und danach kennzeichnen, muss es aber nicht", async ({
  page,
}) => {
  const room = new Room([contribution(2)]);
  await open(page, room);
  await page.getByRole("button", { name: "Beitrag kennzeichnen" }).click();
  await page.getByRole("button", { name: "Als Frage" }).click();
  await draft(page).fill("Woran merken wir das? Siehe https://example.org/a.");
  room.failNextPost = true;
  await send(page);
  await expect(page.getByRole("alert")).toContainText(
    "Entwurf bleibt erhalten",
  );
  await send(page);

  const question = entry(page, 40);
  await expect(question).toContainText("Frage");
  await expect(question.getByRole("link")).toHaveAttribute(
    "href",
    "https://example.org/a",
  );
  expect(room.posts).toHaveLength(2);
  expect(room.posts[1]).toEqual(room.posts[0]);
  expect(room.posts[0].body.purpose).toBe("frage");
  // The next contribution starts free again.
  await expect(page.getByRole("button", { name: "Als Frage" })).toHaveCount(0);

  await openActions(page, 40);
  await question.getByRole("button", { name: /Nicht mehr als Frage/ }).click();
  await expect(question.locator(".mark")).toHaveCount(0);
  await openActions(page, 2);
  await entry(page, 2).getByRole("button", { name: "Als Quelle" }).click();
  await expect(page.getByRole("button", { name: "Quellen 1" })).toBeVisible();
});

test("Ein Link führt zu einem älteren Beitrag, danach zählen nur noch Änderungen", async ({
  page,
}) => {
  const room = new Room(
    Array.from({ length: 30 }, (_, index) => contribution(index + 1)),
    10,
  );
  await open(page, room, `${ROOM}&beitrag=${idOf(4)}`);
  await expect(entry(page, 4)).toBeFocused();
  await expect(entry(page, 4)).toBeInViewport();
  expect(room.pages).toBe(3);

  room.report(contribution(31));
  await expect(entry(page, 31)).toBeAttached({ timeout: 8_000 });
  expect(room.pages).toBe(3);
  expect(room.since[0]).toBe("0");

  // After a restored backup the position is unknown and the room starts over.
  room.messages = [contribution(1), contribution(2)];
  room.changes = [];
  room.expired = true;
  await expect(entry(page, 31)).toHaveCount(0, { timeout: 8_000 });
  await expect(entry(page, 2)).toBeVisible();
});

test("Eine verspätete ältere Seite bringt keinen inzwischen entfernten Text zurück", async ({
  page,
}) => {
  const quoting = (state: "current" | "removed") =>
    contribution(12, {
      references: [
        {
          kind: "verweist_auf",
          message_id: idOf(3),
          revision: 1,
          state,
          author_title: "Jonas",
          excerpt: state === "removed" ? null : "Zurückgezogener Satz.",
        },
      ],
    });
  const room = new Room(
    Array.from({ length: 30 }, (_, index) =>
      index === 11 ? quoting("current") : contribution(index + 1),
    ),
    10,
  );
  await open(page, room);
  await expect(entry(page, 21)).toBeVisible();

  let arrive = () => {};
  room.hold = new Promise((resolve) => (arrive = resolve));
  await page.getByRole("button", { name: "Ältere Beiträge laden" }).click();
  await expect.poll(() => room.pages).toBe(2);
  room.messages = room.messages.map((message) =>
    message.id === idOf(12) ? quoting("removed") : message,
  );
  room.report(
    contribution(3, {
      content: null,
      deleted_at: "2026-12-20T13:00:00Z",
      updated_at: "2026-12-20T13:00:00Z",
      removed_by: "author",
    }),
  );
  await expect.poll(() => room.since.at(-1), { timeout: 15_000 }).toBe("1");
  arrive();

  await expect(entry(page, 12)).toContainText("Der Beitrag wurde entfernt.");
  await expect(page.getByText("Zurückgezogener Satz.")).toHaveCount(0);
  expect(room.pages).toBe(3);
});

test("Eine ältere Seite aus einer verlassenen Ansicht reißt keine Lücke", async ({
  page,
}) => {
  const room = new Room(
    Array.from({ length: 40 }, (_, index) =>
      contribution(index + 1, index === 39 ? { purpose: "quelle" } : {}),
    ),
    10,
  );
  await open(page, room);
  const older = page.getByRole("button", { name: "Ältere Beiträge laden" });
  await older.click();
  await expect(entry(page, 21)).toBeAttached();

  let arrive = () => {};
  room.hold = new Promise((resolve) => (arrive = resolve));
  await older.click();
  await expect.poll(() => room.pages).toBe(3);
  await page.getByRole("button", { name: "Quellen 1" }).click();
  await expect(entry(page, 39)).toHaveCount(0);
  await expect(entry(page, 40)).toBeVisible();
  await page.getByRole("button", { name: "Alles" }).click();
  await expect(entry(page, 31)).toBeAttached();

  const late = page.waitForResponse(/cursor=20/);
  arrive();
  await (await late).finished();
  await older.click();
  await expect(entry(page, 21)).toBeAttached();
  await expect(entry(page, 11)).toHaveCount(0);
});

test("Eine verspätete Antwort auf den eigenen Beitrag bringt keinen entfernten Text zurück", async ({
  page,
}) => {
  const room = new Room([contribution(1), contribution(2)]);
  await open(page, room);
  await openActions(page, 1);
  await page.getByRole("button", { name: "Antworten" }).click();
  await draft(page).fill("Dazu eine Frage.");
  let arrive = () => {};
  room.holdPost = new Promise((resolve) => (arrive = resolve));
  await send(page);
  await expect.poll(() => room.posts.length).toBe(1);

  const reply = room.messages.find(({ id }) => id === idOf(40))!;
  room.messages = room.messages.map((message) =>
    message.id === reply.id
      ? {
          ...reply,
          references: [
            { ...reply.references[0], state: "removed", excerpt: null },
          ],
        }
      : message,
  );
  room.changes = [
    room.messages.find(({ id }) => id === reply.id)!,
    contribution(1, {
      content: null,
      deleted_at: "2026-12-20T13:00:00Z",
      updated_at: "2026-12-20T13:00:00Z",
      removed_by: "author",
    }),
  ];
  await expect.poll(() => room.since.at(-1), { timeout: 15_000 }).toBe("2");
  arrive();

  await expect(draft(page)).toHaveValue("");
  await expect(entry(page, 40)).toContainText("Der Beitrag wurde entfernt.");
  await expect(page.getByText("Beitrag 1 zum Reparieren.")).toHaveCount(0);
});
