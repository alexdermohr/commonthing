import { expect, test, type Page } from "@playwright/test";
import type { ConversationMessage } from "../src/lib/api/nodeConversation";
import { countAspects, PLAIN } from "./fixtures/conversationMessages";
import { mockApiResponses } from "./fixtures/mockApi";

const ROOM_ID = "c1a6c9b1-8c4f-4e6b-a02a-2c9d6a5b6c3a";
const PROPOSAL_ID = "11111111-1111-4111-8111-111111111111";
const ROOM = `/gespraeche?id=${ROOM_ID}`;
const TITLE = "Wie verändert Reparieren eine Nachbarschaft?";

const idOf = (index: number) =>
  `a0000000-0000-4000-8000-${String(index).padStart(12, "0")}`;

function contribution(
  index: number,
  content: string,
  overrides: Partial<ConversationMessage> = {},
): ConversationMessage {
  const time = new Date(Date.UTC(2026, 11, 20, 10, index)).toISOString();
  return {
    id: idOf(index),
    conversation_id: ROOM_ID,
    author_account_id: "e2e-other",
    author_title: index === 1 ? "Jonas" : `Lena ${index}`,
    content,
    created_at: time,
    updated_at: time,
    deleted_at: null,
    ...PLAIN,
    ...overrides,
  };
}

const against = (target: number): Partial<ConversationMessage> => ({
  references: [
    {
      kind: "wendet_ein_gegen",
      message_id: idOf(target),
      revision: 1,
      state: "current",
      author_title: "Jonas",
      excerpt: "…",
    },
  ],
});

const MESSAGES = [
  contribution(1, "Sonntags öffnen.", {
    revision: 2,
    revised_at: "2026-12-20T10:30:00Z",
  }),
  contribution(2, "Sonntags fehlen Leute.", against(1)),
  contribution(3, "Das wird zu laut.", against(1)),
  contribution(4, "Gegen den Lärm hilft nichts.", against(3)),
];

/** A room and the proposals that come from it. */
async function open(
  page: Page,
  role: "weber" | "gast" = "weber",
  centerId: string | null = null,
  reference?: "public" | "limited",
) {
  const posts: { key: string; body: Record<string, unknown> }[] = [];
  const state = {
    created: false,
    failNextPost: false,
    removed: [] as ConversationMessage[],
    posts,
  };
  const proposal = () => ({
    id: PROPOSAL_ID,
    conversation_id: "33333333-3333-5333-8333-333333333333",
    kind: "sachantrag",
    title: posts.at(-1)?.body.title,
    webgemeindezentrum_id: "zentrum",
    applicant_account_id: "e2e-weber",
    applicant_title: "Mira",
    status: "consent",
    created_at: "2026-12-21T10:00:00Z",
    consent_until: "2026-12-28T10:00:00Z",
    veto_count: 0,
    message_count: 0,
    yes_votes: 0,
    no_votes: 0,
    abstain_votes: 0,
    remaining_seconds: 604_800,
  });
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: "e2e-weber", role },
  });
  await page.route(`**/api/conversations/${ROOM_ID}**`, (route) => {
    const url = new URL(route.request().url());
    const aspects = countAspects(MESSAGES);
    if (url.pathname.endsWith("/changes"))
      return route.fulfill({
        json: {
          items: state.removed,
          next_since: "0",
          has_more: false,
          aspects,
        },
      });
    if (url.pathname.endsWith("/messages"))
      return route.fulfill({
        json: {
          items: MESSAGES.filter(
            ({ references }) =>
              !url.searchParams.has("aspect") || references.length,
          ),
          page: { limit: 50, next_cursor: null, has_more: false },
          change_cursor: "0",
          aspects,
        },
      });
    return route.fulfill({
      json: {
        id: ROOM_ID,
        conversation_type: "standalone",
        node_id: null,
        webgemeindezentrum_id: centerId,
        title: TITLE,
        title_moderated: false,
        created_by_account_id: "e2e-other",
        created_by_title: "Jonas",
        related_node_id: reference ? "werkstatt" : null,
        node_access: reference === "public" ? "public" : undefined,
        related_node_title: null,
        lifecycle_state: "active",
        visibility: "public",
        created_at: "2026-12-20T10:00:00Z",
        updated_at: "2026-12-20T10:00:00Z",
        deleted_at: null,
      },
    });
  });
  await page.route("**/api/proposals**", (route) => {
    const request = route.request();
    if (request.method() === "POST") {
      posts.push({
        key: request.headers()["idempotency-key"],
        body: request.postDataJSON(),
      });
      state.created = true;
      if (state.failNextPost) {
        state.failNextPost = false;
        return route.abort("connectionreset");
      }
      return route.fulfill({ status: 201, json: proposal() });
    }
    const url = new URL(request.url());
    if (url.pathname.endsWith(PROPOSAL_ID))
      return route.fulfill({
        json: {
          ...proposal(),
          vetoes: [],
          source: {
            conversation_id: ROOM_ID,
            conversation_title: TITLE,
            references: [
              {
                message_id: idOf(1),
                revision: 2,
                state: "changed",
                objection: false,
                author_title: "Jonas",
                excerpt: "Sonntags öffnen.",
              },
              {
                message_id: idOf(2),
                revision: 1,
                state: "removed",
                objection: true,
                author_title: "Lena 2",
                excerpt: null,
              },
            ],
          },
        },
      });
    // The page with all proposals asks without a conversation.
    const source = url.searchParams.get("source_conversation_id");
    expect([null, ROOM_ID]).toContain(source);
    return route.fulfill({ json: state.created ? [proposal()] : [] });
  });
  await page.goto(ROOM);
  await expect(page.locator(`[id="beitrag-${idOf(4)}"]`)).toBeVisible();
  return state;
}

const actions = (page: Page, index: number) =>
  page
    .locator(`[id="beitrag-${idOf(index)}"]`)
    .getByRole("button", { name: /^Aktionen/ });

for (const reference of ["public", "limited"] as const) {
  test(`Öffentlicher Antrag übernimmt nur öffentliche Knotenbezüge (${reference})`, async ({
    page,
  }) => {
    const state = await open(page, "weber", null, reference);
    await actions(page, 1).click();
    await page.getByRole("button", { name: "Als Antrag stellen" }).click();
    const dialog = page.getByRole("dialog", { name: "Sachantrag stellen" });
    await dialog.getByLabel("Was soll gelten?").fill("Nutzung beraten");
    await dialog.getByRole("button", { name: "Antrag stellen" }).click();
    await expect.poll(() => state.posts.length).toBe(1);
    expect(state.posts[0].body.target_node_id).toBe(
      reference === "public" ? "werkstatt" : undefined,
    );
    expect(state.posts[0].body.source).toMatchObject({
      conversation_id: ROOM_ID,
    });
  });
}

test("Aus einem Beitrag und seinen Einwänden wird ein Antrag, und beide Seiten verweisen aufeinander", async ({
  page,
}) => {
  const state = await open(page);
  await expect(page.getByRole("button", { name: /^Anträge/ })).toHaveCount(0);
  await actions(page, 1).click();
  await page.getByRole("button", { name: "Als Antrag stellen" }).click();

  const dialog = page.getByRole("dialog", { name: "Sachantrag stellen" });
  await expect(dialog.getByLabel("Was soll gelten?")).toBeFocused();
  await expect(dialog).toContainText("Aufgegriffen von Jonas");
  await expect(dialog).toContainText("Sonntags öffnen.");
  // Only objections against this very contribution belong to it.
  await expect(dialog.getByRole("checkbox")).toHaveCount(2);
  await dialog.getByRole("checkbox", { name: /Das wird zu laut/ }).uncheck();
  await dialog.getByLabel("Was soll gelten?").fill("Sonntags öffnen");

  state.failNextPost = true;
  await dialog.getByRole("button", { name: "Antrag stellen" }).click();
  await expect(dialog.getByRole("alert")).toContainText("bleibt erhalten");
  await dialog.getByRole("button", { name: "Antrag stellen" }).click();

  await expect(page).toHaveURL(`/antraege?id=${PROPOSAL_ID}`);
  expect(state.posts).toHaveLength(2);
  expect(state.posts[0].key).toMatch(/^[0-9a-f-]{36}$/);
  expect(state.posts[1]).toEqual(state.posts[0]);
  expect(state.posts[1].body).toEqual({
    kind: "sachantrag",
    title: "Sonntags öffnen",
    source: {
      conversation_id: ROOM_ID,
      references: [
        { message_id: idOf(1), revision: 2 },
        { message_id: idOf(2), revision: 1 },
      ],
    },
  });

  const source = page.getByTestId("proposal-source");
  await expect(source).toContainText("seitdem geändert");
  await expect(source).toContainText("Einwand von Lena 2");
  await expect(source).toContainText("Der Beitrag wurde entfernt.");
  await expect(
    source.getByRole("link", { name: "Beitrag von Jonas" }),
  ).toHaveAttribute("href", `${ROOM}&beitrag=${idOf(1)}`);

  await source.getByRole("link", { name: TITLE }).click();
  const proposals = page.getByRole("button", { name: "Anträge 1" });
  await proposals.click();
  await expect(proposals).toHaveAttribute("aria-expanded", "true");
  await expect(
    page
      .getByRole("region", { name: "Anträge aus diesem Gespräch" })
      .getByRole("link", { name: "Sonntags öffnen" }),
  ).toHaveAttribute("href", `/antraege?id=${PROPOSAL_ID}`);
});

test("Der Antragsdialog passt auf ein schmales Telefon und gibt den Fokus zurück", async ({
  page,
}) => {
  await page.setViewportSize({ width: 320, height: 568 });
  await open(page);
  await actions(page, 1).click();
  const trigger = page.getByRole("button", { name: "Als Antrag stellen" });
  await trigger.click();
  const dialog = page.getByRole("dialog", { name: "Sachantrag stellen" });
  await expect(dialog.getByRole("checkbox")).toHaveCount(2);
  const box = (await dialog.boundingBox())!;
  expect(box.x).toBeGreaterThanOrEqual(0);
  expect(box.x + box.width).toBeLessThanOrEqual(320);
  expect(box.height).toBeLessThanOrEqual(568);
  expect(
    await dialog.evaluate((node) => node.scrollWidth <= node.clientWidth),
  ).toBe(true);
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await expect(trigger).toBeFocused();
});

test("Was während des Schreibens entfernt wird, zeigt und nennt der Antrag nicht mehr", async ({
  page,
}) => {
  const state = await open(page);
  await actions(page, 1).click();
  await page.getByRole("button", { name: "Als Antrag stellen" }).click();
  const dialog = page.getByRole("dialog", { name: "Sachantrag stellen" });
  await expect(dialog.getByRole("checkbox")).toHaveCount(2);
  await dialog.getByLabel("Was soll gelten?").fill("Sonntags öffnen");
  state.removed = MESSAGES.slice(0, 2).map((message) => ({
    ...message,
    content: null,
    deleted_at: "2026-12-20T13:00:00Z",
    updated_at: "2026-12-20T13:00:00Z",
  }));

  await expect(dialog).toContainText(
    "Der aufgegriffene Beitrag wurde entfernt",
    {
      timeout: 8_000,
    },
  );
  await expect(dialog).not.toContainText("Sonntags fehlen Leute.");
  await dialog.getByRole("button", { name: "Antrag stellen" }).click();
  await expect(page).toHaveURL(`/antraege?id=${PROPOSAL_ID}`);
  expect(state.posts[0].body.source).toEqual({
    conversation_id: ROOM_ID,
    references: [{ message_id: idOf(3), revision: 1 }],
  });
});

test("Ein entfernter Einwand verschwindet auch, wenn der Raum nur einen Bereich zeigt", async ({
  page,
}) => {
  const state = await open(page);
  await page.getByRole("button", { name: /^Einwände/ }).click();
  await expect(page.locator(`[id="beitrag-${idOf(1)}"]`)).toHaveCount(0);
  await actions(page, 3).click();
  await page.getByRole("button", { name: "Als Antrag stellen" }).click();
  const dialog = page.getByRole("dialog", { name: "Sachantrag stellen" });
  await expect(dialog.getByRole("checkbox")).toHaveCount(1);
  await dialog.getByLabel("Was soll gelten?").fill("Sonntags öffnen");
  state.removed = [
    {
      ...MESSAGES[3],
      content: null,
      references: [],
      deleted_at: "2026-12-20T13:00:00Z",
      updated_at: "2026-12-20T13:00:00Z",
    },
  ];

  await expect(dialog.getByRole("checkbox")).toHaveCount(0, { timeout: 8_000 });
  await dialog.getByRole("button", { name: "Antrag stellen" }).click();
  await expect(page).toHaveURL(`/antraege?id=${PROPOSAL_ID}`);
  expect(state.posts[0].body.source).toEqual({
    conversation_id: ROOM_ID,
    references: [{ message_id: idOf(3), revision: 1 }],
  });
});

test("Ein Antrag aus dem Gespräch eines Zentrums geht an dieses Zentrum", async ({
  page,
}) => {
  const state = await open(page, "weber", "zentrum-nord");
  await actions(page, 4).click();
  await page.getByRole("button", { name: "Als Antrag stellen" }).click();
  const dialog = page.getByRole("dialog", { name: "Sachantrag stellen" });
  await dialog.getByLabel("Was soll gelten?").fill("Sonntags öffnen");
  await dialog.getByRole("button", { name: "Antrag stellen" }).click();
  await expect(page).toHaveURL(`/antraege?id=${PROPOSAL_ID}`);
  expect(state.posts[0].body.webgemeindezentrum_id).toBe("zentrum-nord");
});

test("Ein offener Raum zeigt einen Antrag, den jemand anderes stellt", async ({
  page,
}) => {
  await page.clock.install();
  const state = await open(page);
  state.posts.push({ key: "", body: { title: "Sonntags öffnen" } });
  state.created = true;
  const proposals = page.getByRole("button", { name: "Anträge 1" });
  await expect
    .poll(async () => {
      await page.clock.runFor(5_000);
      return proposals.count();
    })
    .toBe(1);
});

test("Wer keine Sachanträge stellen darf, bekommt sie nicht angeboten", async ({
  page,
}) => {
  await open(page, "gast");
  await actions(page, 1).click();
  await expect(
    page.getByRole("button", { name: "Einwand erheben" }),
  ).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Als Antrag stellen" }),
  ).toHaveCount(0);
});
