import { readFileSync } from "node:fs";
import { expect, test, type Page, type Route } from "@playwright/test";
import type { ConversationMessage } from "../src/lib/api/nodeConversation";
import { countAspects, PLAIN } from "./fixtures/conversationMessages";
import { mockApiResponses } from "./fixtures/mockApi";

const GUEST_ID = "guest-governance-e2e";
const WEBER_ID = "weber-governance-e2e";
const PROPOSAL_ID = "11111111-1111-4111-8111-111111111111";
const SECOND_PROPOSAL_ID = "22222222-2222-4222-8222-222222222222";
const CONVERSATION_ID = "33333333-3333-5333-8333-333333333333";

function proposal(
  status: "consent" | "voting" = "consent",
  messageCount: number | null = 1,
) {
  return {
    id: PROPOSAL_ID,
    conversation_id: CONVERSATION_ID,
    kind: "weberantrag",
    webgemeindezentrum_id: "webgemeindezentrum-hammer-park",
    applicant_account_id: GUEST_ID,
    applicant_title: "Gast im Test",
    summary: "Ich möchte Verantwortung im Weltgewebe übernehmen.",
    status,
    created_at: "2026-07-14T10:00:00Z",
    consent_until: "2026-07-21T10:00:00Z",
    voting_until: status === "voting" ? "2026-07-28T10:00:00Z" : undefined,
    veto_count: status === "voting" ? 1 : 0,
    ...(messageCount === null ? {} : { message_count: messageCount }),
    yes_votes: 0,
    no_votes: 0,
    abstain_votes: 0,
    remaining_seconds: 604800,
    vetoes:
      status === "voting"
        ? [
            {
              weber_account_id: WEBER_ID,
              weber_title: "Weber im Test",
              reason: "Die offene Frage soll gemeinsam beraten werden.",
              created_at: "2026-07-15T10:00:00Z",
            },
          ]
        : [],
  };
}

function sachProposal() {
  return {
    ...proposal("consent", 0),
    kind: "sachantrag",
    title: "Werkstatt dauerhaft öffnen",
    target_node_id: "node-werkstatt",
    target_node_title: "Offene Werkstatt",
    applicant_account_id: WEBER_ID,
    applicant_title: "Weber im Test",
    summary: "Die Ortsweberei soll verlässliche Öffnungszeiten beschließen.",
    vetoes: [],
  };
}

function contribution(
  id: string,
  authorId: string,
  content: string,
): ConversationMessage {
  return {
    id,
    conversation_id: CONVERSATION_ID,
    author_account_id: authorId,
    author_title: authorId === WEBER_ID ? "Weber im Test" : "Gast im Test",
    content,
    created_at: "2026-07-14T12:00:00Z",
    updated_at: "2026-07-14T12:00:00Z",
    deleted_at: null,
    ...PLAIN,
  };
}

/** The one conversation behind the proposal, as the room reads and writes it. */
async function installProposalConversation(
  page: Page,
  messages: ConversationMessage[],
) {
  const state = { closed: false, posts: [] as unknown[] };
  await page.route(`**/api/conversations/${CONVERSATION_ID}**`, (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    const page = {
      items: messages,
      page: { limit: 50, next_cursor: null, has_more: false },
      change_cursor: "stand",
      next_since: "stand",
      has_more: false,
      aspects: countAspects(messages),
    };
    if (path.endsWith("/changes")) return route.fulfill({ json: page });
    if (!path.endsWith("/messages"))
      return route.fulfill({
        json: {
          id: CONVERSATION_ID,
          conversation_type: "governance_proposal",
          proposal_id: PROPOSAL_ID,
          node_id: null,
          title: "Weberstatus für Gast im Test",
          title_moderated: false,
          created_by_account_id: null,
          created_by_title: null,
          related_node_id: null,
          related_node_title: null,
          lifecycle_state: state.closed ? "closed" : "active",
          visibility: "public",
          created_at: "2026-07-14T10:00:00Z",
          updated_at: "2026-07-14T10:00:00Z",
          deleted_at: null,
        },
      });
    if (request.method() === "GET") return route.fulfill({ json: page });
    if (state.closed)
      return route.fulfill({
        status: 409,
        json: { code: "conversation_closed", message: "" },
      });
    const body = request.postDataJSON() as { content: string };
    state.posts.push(body);
    const created = contribution(
      `message-new-${state.posts.length}`,
      GUEST_ID,
      body.content,
    );
    messages.push(created);
    return route.fulfill({ status: 201, json: created });
  });
  return state;
}

async function installGovernanceRoutes(
  page: Page,
  options: {
    initialStatus?: "consent" | "voting";
    existingApplicantId?: string;
    initialMessageCount?: number;
    omitMessageCount?: boolean;
    rawListMessageCount?: string;
  } = {},
) {
  let currentStatus = options.initialStatus ?? "consent";
  const initialMessageCount = options.initialMessageCount ?? 1;
  const messages = Array.from({ length: initialMessageCount }, (_, index) =>
    contribution(
      `message-${index + 1}`,
      WEBER_ID,
      "Willkommen im öffentlichen Gesprächsraum.",
    ),
  );
  const conversation = await installProposalConversation(page, messages);
  const requests: Array<{ method: string; pathname: string; body: unknown }> =
    [];

  await page.route("**/api/proposals**", async (route: Route) => {
    const request = route.request();
    const url = new URL(request.url());
    const method = request.method();
    const body = request.postData() ? request.postDataJSON() : null;
    requests.push({ method, pathname: url.pathname, body });

    if (url.pathname === "/api/proposals" && method === "GET") {
      const listedProposal = {
        ...proposal(
          currentStatus,
          options.omitMessageCount ? null : messages.length,
        ),
        applicant_account_id: options.existingApplicantId ?? GUEST_ID,
      };
      let responseBody = JSON.stringify([listedProposal]);
      if (options.rawListMessageCount) {
        responseBody = responseBody.replace(
          /"message_count":-?\d+(?:\.\d+)?(?:e[+-]?\d+)?/i,
          `"message_count":${options.rawListMessageCount}`,
        );
      }
      return route.fulfill({
        status: 200,
        contentType: "application/json",
        body: responseBody,
      });
    }
    if (url.pathname === "/api/proposals" && method === "POST") {
      return route.fulfill({
        status: 201,
        contentType: "application/json",
        body: JSON.stringify(proposal("consent", 0)),
      });
    }
    if (url.pathname === `/api/proposals/${PROPOSAL_ID}` && method === "GET") {
      return route.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          ...proposal(
            currentStatus,
            options.omitMessageCount ? undefined : messages.length,
          ),
          applicant_account_id: options.existingApplicantId ?? GUEST_ID,
          own_vote: undefined,
        }),
      });
    }
    if (
      url.pathname === `/api/proposals/${PROPOSAL_ID}/veto` &&
      method === "POST"
    ) {
      currentStatus = "voting";
      return route.fulfill({
        status: 201,
        contentType: "application/json",
        body: JSON.stringify({
          weber_account_id: WEBER_ID,
          weber_title: "Weber im Test",
          reason: (body as { reason: string }).reason,
          created_at: "2026-07-15T10:00:00Z",
        }),
      });
    }
    if (
      url.pathname === `/api/proposals/${PROPOSAL_ID}/vote` &&
      method === "PUT"
    ) {
      return route.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify(body),
      });
    }
    return route.fulfill({ status: 404 });
  });

  return {
    requests,
    conversation,
    setStatus: (status: "consent" | "voting") => (currentStatus = status),
  };
}

test("the map drops the Governance fan while the canonical governance filters stay available", async ({
  page,
}) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: WEBER_ID, role: "weber" },
  });
  await page.goto("/map");

  await expect(page.getByTestId("governance-fan-trigger")).toHaveCount(0);
  await expect(page.getByTestId("tool-fan-weave")).toBeVisible();
  await expect(page.locator("#tool-fan-actions")).toHaveCount(0);
  await expect(page.getByTestId("tool-fan-proposals")).toHaveCount(0);

  await page.goto("/antraege");
  const expectedFilters = [
    ["Alle", "/antraege"],
    ["Offen", "/antraege?status=consent"],
    ["Vetos", "/antraege?ereignis=veto"],
    ["Gespräche", "/antraege?ereignis=gespraech"],
    ["Abstimmungen", "/antraege?status=voting"],
  ] as const;
  for (const [label, href] of expectedFilters) {
    await expect(
      page.getByRole("link", { name: label, exact: true }),
    ).toHaveAttribute("href", href);
  }
});

test("the five canonical governance filters stay usable at 320 pixels", async ({
  page,
}) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: WEBER_ID, role: "weber" },
  });
  await page.setViewportSize({ width: 320, height: 568 });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("/antraege");

  const filters = page.locator(".proposal-filters a");
  await expect(filters).toHaveCount(5);
  for (let index = 0; index < 5; index += 1) {
    const box = await filters.nth(index).boundingBox();
    expect(box, `governance filter ${index} has no visible box`).not.toBeNull();
    expect(box!.x).toBeGreaterThanOrEqual(0);
    expect(box!.x + box!.width).toBeLessThanOrEqual(320);
    expect(box!.height).toBeGreaterThanOrEqual(44);
  }
});

test("veto and conversation links resolve to their factual governance views", async ({
  page,
}) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: WEBER_ID, role: "weber" },
  });
  const governance = await installGovernanceRoutes(page, {
    initialStatus: "voting",
    initialMessageCount: 1,
  });

  await page.goto("/antraege?ereignis=veto");
  await expect(
    page.getByRole("heading", { name: "Anträge mit Veto" }),
  ).toBeVisible();
  await expect(page.getByText("Weberstatus für Gast im Test")).toBeVisible();

  governance.setStatus("consent");
  await page.goto("/antraege?ereignis=gespraech");
  await expect(page.getByRole("heading", { name: "Gespräche" })).toBeVisible();
  await expect(page.getByText("Weberstatus für Gast im Test")).toBeVisible();
  await expect(page.getByText("1 Beitrag", { exact: true })).toBeVisible();
});

test("Sachantrag list and detail keep the same center decision linked to its node", async ({
  page,
}) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: "other-weber", role: "weber" },
  });
  await page.route("**/api/proposals**", async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/proposals") {
      return route.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify([sachProposal()]),
      });
    }
    if (url.pathname === `/api/proposals/${PROPOSAL_ID}`) {
      return route.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify(sachProposal()),
      });
    }
    return route.fulfill({ status: 404 });
  });
  await installProposalConversation(page, []);

  await page.goto("/antraege");
  await expect(
    page.getByRole("heading", { name: "Werkstatt dauerhaft öffnen" }),
  ).toBeVisible();
  await expect(
    page.getByRole("link", { name: "Offene Werkstatt" }),
  ).toHaveAttribute("href", "/map?focus=node%3Anode-werkstatt");

  await page.getByRole("link", { name: "Werkstatt dauerhaft öffnen" }).click();
  await expect(page.getByText("Sachantrag", { exact: true })).toBeVisible();
  await expect(
    page.getByRole("link", { name: "Offene Werkstatt" }),
  ).toHaveAttribute("href", "/map?focus=node%3Anode-werkstatt");
});

test("the conversation view treats a legacy API without message_count as empty", async ({
  page,
}) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: WEBER_ID, role: "weber" },
  });
  await installGovernanceRoutes(page, {
    initialStatus: "voting",
    omitMessageCount: true,
  });

  await page.goto("/antraege?ereignis=gespraech");
  await expect(page.getByRole("heading", { name: "Gespräche" })).toBeVisible();
  await expect(page.getByText("Weberstatus für Gast im Test")).toHaveCount(0);
  await expect(
    page.getByText("Noch gibt es keine Gespräche mit Beiträgen."),
  ).toBeVisible();
});

test("the conversation view rejects a non-finite message count", async ({
  page,
}) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: WEBER_ID, role: "weber" },
  });
  await installGovernanceRoutes(page, {
    initialStatus: "voting",
    rawListMessageCount: "1e400",
  });

  await page.goto("/antraege?ereignis=gespraech");
  await expect(page.getByText("Weberstatus für Gast im Test")).toHaveCount(0);
  await expect(
    page.getByText("Noch gibt es keine Gespräche mit Beiträgen."),
  ).toBeVisible();
});

test("query navigation rebinds detail and mutations to the selected proposal", async ({
  page,
}) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: WEBER_ID, role: "weber" },
  });

  let releaseFirstDetail!: () => void;
  const firstDetailGate = new Promise<void>((resolve) => {
    releaseFirstDetail = resolve;
  });
  let markFirstDetailRequested!: () => void;
  const firstDetailRequested = new Promise<void>((resolve) => {
    markFirstDetailRequested = resolve;
  });
  const vetoPosts: string[] = [];

  await page.route("**/api/proposals**", async (route: Route) => {
    const request = route.request();
    const url = new URL(request.url());
    const method = request.method();

    if (url.pathname === "/api/proposals" && method === "GET") {
      return route.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify([
          {
            ...proposal("consent", 0),
            id: PROPOSAL_ID,
            applicant_title: "Antrag Alpha",
          },
          {
            ...proposal("consent", 0),
            id: SECOND_PROPOSAL_ID,
            applicant_title: "Antrag Beta",
          },
        ]),
      });
    }

    const detailMatch = url.pathname.match(/^\/api\/proposals\/([^/]+)$/);
    if (detailMatch && method === "GET") {
      const proposalId = detailMatch[1];
      if (proposalId === PROPOSAL_ID) {
        markFirstDetailRequested();
        await firstDetailGate;
      }
      return route.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          ...proposal("consent", 0),
          id: proposalId,
          applicant_title:
            proposalId === PROPOSAL_ID ? "Antrag Alpha" : "Antrag Beta",
          own_vote: undefined,
        }),
      });
    }

    if (url.pathname.endsWith("/veto") && method === "POST") {
      vetoPosts.push(url.pathname);
      return route.fulfill({
        status: 201,
        json: {
          weber_account_id: WEBER_ID,
          weber_title: "Weber im Test",
          reason: (request.postDataJSON() as { reason: string }).reason,
          created_at: "2026-07-27T15:00:00Z",
        },
      });
    }

    return route.fulfill({ status: 404 });
  });

  await installProposalConversation(page, []);
  await page.goto(`/antraege?id=${PROPOSAL_ID}`);
  await firstDetailRequested;
  await page.evaluate((proposalId) => {
    const link = document.createElement("a");
    link.href = `/antraege?id=${proposalId}`;
    link.textContent = "Zu Antrag Beta";
    document.body.append(link);
  }, SECOND_PROPOSAL_ID);
  await page.getByRole("link", { name: "Zu Antrag Beta" }).click();

  await expect(
    page.getByRole("heading", { name: "Antrag Beta" }),
  ).toBeVisible();
  await page.getByTestId("veto-form").locator("summary").click();
  await page
    .getByPlaceholder("Konkreter Einwand und mögliche Lösung")
    .fill("Einwand zu Beta");
  await page.getByRole("button", { name: "Veto einlegen" }).click();
  await expect
    .poll(() => vetoPosts)
    .toEqual([`/api/proposals/${SECOND_PROPOSAL_ID}/veto`]);

  releaseFirstDetail();
  await expect(
    page.getByRole("heading", { name: "Antrag Beta" }),
  ).toBeVisible();
  await expect(page.getByRole("heading", { name: "Antrag Alpha" })).toHaveCount(
    0,
  );
});

test("the conversation of a proposal opens full screen and leads back", async ({
  page,
}) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: GUEST_ID, role: "gast" },
  });
  const governance = await installGovernanceRoutes(page, {
    initialMessageCount: 0,
  });

  await page.goto(`/antraege?id=${PROPOSAL_ID}`);
  const preview = page.getByTestId("proposal-conversation");
  await expect(preview).toContainText("Noch keine Beiträge.");
  await preview.getByRole("link", { name: "Gespräch beginnen" }).click();

  await expect(page).toHaveURL(new RegExp(`id=${CONVERSATION_ID}$`));
  const room = page.getByTestId("conversation-room");
  await expect(room.getByTestId("room-proposal")).toContainText(
    /Einspruchsfrist\s+noch 7 Tage/,
  );
  await room.getByLabel("Neuer Beitrag").fill("Erster belegter Beitrag");
  await room.getByRole("button", { name: "Beitrag veröffentlichen" }).click();
  await expect(room.getByText("Erster belegter Beitrag")).toBeVisible();
  expect(governance.conversation.posts).toEqual([
    { content: "Erster belegter Beitrag" },
  ]);

  await room.getByRole("link", { name: "Zum Antrag" }).click();
  await expect(preview).toContainText("Erster belegter Beitrag");
  await page.getByRole("link", { name: "Alle Anträge" }).click();
  await expect(page.getByText("1 Beitrag", { exact: true })).toBeVisible();
});

test("an open room notices the decision on its own", async ({ page }) => {
  await page.clock.install();
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: GUEST_ID, role: "gast" },
  });
  const governance = await installGovernanceRoutes(page);
  await page.goto(`/gespraeche?id=${CONVERSATION_ID}`);
  const room = page.getByTestId("conversation-room");
  await expect(room.getByLabel("Neuer Beitrag")).toBeVisible();

  governance.conversation.closed = true;
  await expect
    .poll(async () => {
      await page.clock.runFor(5_000);
      return room.getByRole("textbox").count();
    })
    .toBe(0);
  await expect(room.getByText("Willkommen im öffentlichen")).toBeVisible();
});

test("a decision while writing closes the room and keeps the draft to copy", async ({
  page,
}) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: GUEST_ID, role: "gast" },
  });
  const governance = await installGovernanceRoutes(page);
  await page.goto(`/gespraeche?id=${CONVERSATION_ID}`);
  const room = page.getByTestId("conversation-room");
  await room.getByLabel("Neuer Beitrag").fill("Noch nicht gesendet");
  governance.conversation.closed = true;
  await room.getByRole("button", { name: "Beitrag veröffentlichen" }).click();

  await expect(room.getByRole("alert")).toContainText("entschieden");
  const draft = room.getByLabel("Ungesendeter Entwurf zum Kopieren");
  await expect(draft).toHaveValue("Noch nicht gesendet");
  await expect(draft).toHaveAttribute("readonly", "");
  await expect(
    room.getByRole("button", { name: "Beitrag veröffentlichen" }),
  ).toHaveCount(0);

  await page.reload();
  await expect(room.getByText("Willkommen im öffentlichen")).toBeVisible();
  // The draft outlives the reload until its author lets go of it.
  await expect(room.getByRole("textbox")).toHaveValue("Noch nicht gesendet");
  await room.getByRole("button", { name: "Entwurf verwerfen" }).click();
  await expect(room.getByRole("textbox")).toHaveCount(0);
  // Without a draft the closed room is there to read and offers no field.
  await page.reload();
  await expect(room.getByText("Willkommen im öffentlichen")).toBeVisible();
  await expect(room.getByRole("textbox")).toHaveCount(0);
  await room.getByRole("button", { name: /^Weberstatus/ }).click();
  await expect(
    room.getByText("nimmt aber keine Beiträge mehr an"),
  ).toBeVisible();
});

test("the conversation view excludes voting proposals without contributions", async ({
  page,
}) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: WEBER_ID, role: "weber" },
  });
  await installGovernanceRoutes(page, {
    initialStatus: "voting",
    initialMessageCount: 0,
  });

  await page.goto("/antraege?ereignis=gespraech");
  await expect(page.getByRole("heading", { name: "Gespräche" })).toBeVisible();
  await expect(page.getByText("Weberstatus für Gast im Test")).toHaveCount(0);
  await expect(
    page.getByText("Noch gibt es keine Gespräche mit Beiträgen."),
  ).toBeVisible();
});

test("a guest reaches the Weber application through the existing role badge", async ({
  page,
}) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: GUEST_ID, role: "gast" },
  });
  const governance = await installGovernanceRoutes(page, {
    existingApplicantId: "another-guest",
  });
  await page.goto("/map");
  const applicationAction = page.getByTestId("topbar-guest-badge");
  await expect(applicationAction).toHaveAttribute("data-state", "available");
  await expect(applicationAction).toHaveAttribute(
    "href",
    "/antraege#antrag-stellen",
  );
  await applicationAction.click();
  await expect(page).toHaveURL(/\/antraege#antrag-stellen$/);
  await expect(page.locator("#antrag-stellen")).toBeFocused({ timeout: 500 });
  await expect
    .poll(() =>
      governance.requests.some(
        (entry) =>
          entry.method === "GET" && entry.pathname === "/api/proposals",
      ),
    )
    .toBe(true);
});

test("guest exit requests fresh step-up confirmation before deleting the account", async ({
  page,
}) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: GUEST_ID, role: "gast" },
  });
  await installGovernanceRoutes(page);

  let exitRequests = 0;
  let stepUpBody: unknown = null;
  await page.route("**/api/accounts/me/exit", async (route: Route) => {
    exitRequests += 1;
    await route.fulfill({
      status: 403,
      contentType: "application/json",
      body: JSON.stringify({
        error: "STEP_UP_REQUIRED",
        challenge_id: "guest-exit-challenge",
      }),
    });
  });
  await page.route(
    "**/api/auth/step-up/magic-link/request",
    async (route: Route) => {
      stepUpBody = route.request().postDataJSON();
      await route.fulfill({ status: 204 });
    },
  );

  page.once("dialog", async (dialog) => {
    expect(dialog.type()).toBe("confirm");
    expect(dialog.message()).toContain("Bestätigungslink");
    await dialog.accept();
  });

  await page.goto("/antraege");
  await page.getByText("Gastkonto auflösen").click();
  await page
    .getByRole("button", { name: "commonThing vollständig verlassen" })
    .click();

  await expect.poll(() => exitRequests).toBe(1);
  await expect
    .poll(() => stepUpBody)
    .toEqual({
      challenge_id: "guest-exit-challenge",
    });
  await expect(
    page.getByText(
      "Bestätigungslink gesendet. Dein Gastkonto bleibt bestehen, bis du den Link in deiner E-Mail bestätigst.",
    ),
  ).toBeVisible();
  await expect(page).toHaveURL(/\/antraege$/);
});

for (const phase of ["module", "challenge"] as const) {
  test(
    "guest exit keeps its requested account during " + phase + " loading",
    async ({ page }) => {
      await mockApiResponses(page, {
        auth: { authenticated: true, account_id: GUEST_ID, role: "gast" },
      });
      await installGovernanceRoutes(page);
      let account = GUEST_ID;
      await page.route("**/api/auth/me", (route) =>
        route.fulfill({
          json: { authenticated: true, account_id: account, role: "gast" },
        }),
      );
      let release!: () => void;
      const pending = new Promise<void>((resolve) => {
        release = resolve;
      });
      let requests = 0;
      let stepUps = 0;
      await page.route("**/api/accounts/me/exit", async (route) => {
        requests++;
        if (phase === "challenge") await pending;
        await route.fulfill({
          status: 403,
          json: {
            error: "STEP_UP_REQUIRED",
            challenge_id: "old-account-challenge",
          },
        });
      });
      await page.route(
        "**/api/auth/step-up/magic-link/request",
        async (route) => {
          stepUps++;
          await route.fulfill({ status: 204 });
        },
      );
      const manifest = JSON.parse(
        readFileSync(".svelte-kit/output/client/.vite/manifest.json", "utf8"),
      ) as Record<string, { file?: string; name?: string }>;
      const guestExit =
        manifest["src/lib/ui/guestExitFlow.ts"]?.file ??
        Object.values(manifest).find(
          (record) => record.name === "guestExitFlow",
        )?.file;
      expect(guestExit).toBeTruthy();
      if (phase === "module") {
        await page.route("**/" + guestExit!, async (route) => {
          await pending;
          await route.continue();
        });
      }
      await page.goto("/antraege");
      await page.getByText("Gastkonto auflösen").click();
      const button = page.getByRole("button", {
        name: "commonThing vollständig verlassen",
      });
      await expect(button).toBeVisible();
      const requested = page.waitForRequest(
        phase === "module" ? "**/" + guestExit! : "**/api/accounts/me/exit",
      );
      let confirmations = 0;
      page.once("dialog", async (dialog) => {
        confirmations++;
        await dialog.accept();
      });
      try {
        await button.click();
        await requested;
        account = "other-guest";
        const changed = await page.evaluate(async () => {
          const refresh = (
            window as Window & {
              __commonthingE2ERecheckAuth?: () => Promise<{
                account_id?: string;
              }>;
            }
          ).__commonthingE2ERecheckAuth;
          if (!refresh) throw new Error("Missing session refresh hook");
          return refresh();
        });
        expect(changed.account_id).toBe("other-guest");
      } finally {
        release();
      }
      await expect(page.getByRole("alert")).toContainText(
        "Das angemeldete Konto hat sich geändert",
      );
      expect(confirmations).toBe(phase === "module" ? 0 : 1);
      expect(requests).toBe(phase === "module" ? 0 : 1);
      expect(stepUps).toBe(0);
      await expect(button).toBeEnabled();
    },
  );
}

test("client-side hash navigation focuses the Weber application without remounting", async ({
  page,
}) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: GUEST_ID, role: "gast" },
  });
  await installGovernanceRoutes(page);
  await page.goto("/antraege");
  await expect(
    page.getByRole("heading", { name: "Weberstatus beantragen" }),
  ).toBeVisible();

  await page.evaluate(() => {
    (window as Window & { __intraPageProbe?: string }).__intraPageProbe =
      "preserved";
    const link = document.createElement("a");
    link.href = "/antraege#antrag-stellen";
    link.textContent = "Zum Antrag";
    link.dataset.testid = "intra-page-application-link";
    document.body.appendChild(link);
  });
  await page.getByTestId("intra-page-application-link").click();

  await expect(page).toHaveURL(/\/antraege#antrag-stellen$/);
  await expect(page.locator("#antrag-stellen")).toBeFocused();
  await expect
    .poll(() =>
      page.evaluate(
        () =>
          (window as Window & { __intraPageProbe?: string }).__intraPageProbe,
      ),
    )
    .toBe("preserved");
});

test("initial hash load does not steal focus after the user moves it", async ({
  page,
}) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: GUEST_ID, role: "gast" },
  });
  let releaseAuthResponse!: () => void;
  const authResponseGate = new Promise<void>((resolve) => {
    releaseAuthResponse = resolve;
  });
  await page.route("**/api/auth/me", async (route) => {
    await authResponseGate;
    await route.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        authenticated: true,
        account_id: GUEST_ID,
        role: "gast",
      }),
    });
  });
  await installGovernanceRoutes(page);
  await page.goto("/antraege#antrag-stellen");

  const backLink = page.getByRole("link", { name: "Zur Karte" });
  await backLink.focus();
  await expect(backLink).toBeFocused();
  releaseAuthResponse();

  await expect(
    page.getByRole("heading", { name: "Weberstatus beantragen" }),
  ).toBeVisible();
  await expect(backLink).toBeFocused();
});

test("guest can read, discuss, and submit the own Weber application", async ({
  page,
}) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: GUEST_ID, role: "gast" },
  });
  const governance = await installGovernanceRoutes(page, {
    existingApplicantId: "another-guest",
  });
  await page.goto("/antraege");

  await expect(
    page.getByRole("heading", { name: "Anträge", exact: true }),
  ).toBeVisible();
  await expect(
    page.getByRole("heading", { name: "Weberstatus beantragen" }),
  ).toBeVisible();
  await expect(page.getByText("Weberstatus für Gast im Test")).toBeVisible();
  await page
    .getByLabel("Kurze Vorstellung oder Begründung")
    .fill("  Ich möchte mitweben.  ");
  await page.getByRole("button", { name: "Weberstatus beantragen" }).click();

  const create = governance.requests.find(
    (entry) => entry.method === "POST" && entry.pathname === "/api/proposals",
  );
  expect(create?.body).toEqual({
    kind: "weberantrag",
    summary: "Ich möchte mitweben.",
  });

  const directFadenWrites: string[] = [];
  page.on("request", (request) => {
    const url = new URL(request.url());
    if (url.pathname === "/api/edges" && request.method() !== "GET") {
      directFadenWrites.push(request.method());
    }
  });

  await page.goto(`/antraege?id=${PROPOSAL_ID}`);
  await expect(
    page.getByRole("heading", { name: "Ablauf dieses Antrags" }),
  ).toBeVisible();
  await expect(
    page.getByTestId("proposal-process-step-consent"),
  ).toHaveAttribute("aria-current", "step");
  // Nothing happened yet, so there is no zero to read.
  await expect(page.getByTestId("proposal-process-vetoes")).toHaveCount(0);
  await expect(page.getByTestId("proposal-process-messages")).toContainText(
    "1",
  );
  await expect(page.getByTestId("proposal-process-votes")).toHaveCount(0);
  await expect(
    page.getByRole("heading", { name: "Fäden dieses Antrags" }),
  ).toHaveCount(0);
  expect(directFadenWrites).toEqual([]);
  await expect(
    page.getByText("Willkommen im öffentlichen Gesprächsraum."),
  ).toBeVisible();
  await page.getByRole("link", { name: "Gespräch öffnen" }).click();
  await page
    .getByLabel("Neuer Beitrag")
    .fill("Ich erläutere meinen Antrag als Gast.");
  await page.getByRole("button", { name: "Beitrag veröffentlichen" }).click();
  await expect(
    page.getByText("Ich erläutere meinen Antrag als Gast."),
  ).toBeVisible();
});

test("withdrawal identifies the selected Sachantrag even with a long title", async ({
  page,
}) => {
  await page.setViewportSize({ width: 320, height: 568 });
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: WEBER_ID, role: "weber" },
  });
  const ownProposal = {
    ...sachProposal(),
    id: SECOND_PROPOSAL_ID,
    title: "Werkstatt " + "Öffnungszeit".repeat(7),
  };
  await installGovernanceRoutes(page);
  await page.route(`**/api/proposals/${ownProposal.id}`, (route) =>
    route.fulfill({ json: ownProposal }),
  );
  await page.goto(`/antraege?id=${ownProposal.id}`);
  const trigger = page.getByRole("button", {
    name: "Antrag zurückziehen",
    exact: true,
  });
  await trigger.click();
  const dialog = page.getByRole("alertdialog");
  await expect(dialog).toHaveAccessibleName(
    `Antrag wirklich zurückziehen? ${ownProposal.title}`,
  );
  await expect(
    dialog.getByText(ownProposal.title, { exact: true }),
  ).toBeVisible();
  expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(
    true,
  );
  await dialog.getByRole("button", { name: "Abbrechen" }).click();
  await expect(trigger).toBeFocused();
});

test("withdrawal changes nothing on cancel and Escape and submits once on confirmation", async ({
  page,
}) => {
  await page.setViewportSize({ width: 320, height: 640 });
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: GUEST_ID, role: "gast" },
  });
  const governance = await installGovernanceRoutes(page);
  const withdrawals: string[] = [];
  await page.route("**/api/proposals/*/withdraw", async (route) => {
    const request = route.request();
    withdrawals.push(request.method() + " " + new URL(request.url()).pathname);
    await route.fulfill({
      json: {
        ...proposal(),
        status: "withdrawn",
        remaining_seconds: undefined,
      },
    });
  });
  await page.goto(`/antraege?id=${PROPOSAL_ID}`);
  const trigger = page.getByRole("button", {
    name: "Antrag zurückziehen",
    exact: true,
  });
  const dialog = page.getByRole("alertdialog", {
    name: "Antrag wirklich zurückziehen? Weberstatus für Gast im Test",
    exact: true,
  });
  const cancel = dialog.getByRole("button", { name: "Abbrechen" });
  const confirm = dialog.getByRole("button", {
    name: "Endgültig zurückziehen",
  });

  await trigger.press("Enter");
  await expect(cancel).toBeFocused();
  await expect(
    dialog.getByText("Weberstatus für Gast im Test", { exact: true }),
  ).toBeVisible();
  await expect(dialog).toHaveAccessibleDescription(
    /endgültig.*bleiben sichtbar/,
  );
  await expect(confirm).toBeInViewport();
  expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(
    true,
  );
  await page.keyboard.press("Enter");
  await expect(dialog).toBeHidden();
  await expect(trigger).toBeFocused();

  await trigger.click();
  await expect(cancel).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(trigger).toBeFocused();
  expect(withdrawals).toEqual([]);

  await trigger.click();
  await page.keyboard.press("Tab");
  await expect(confirm).toBeFocused();
  await page.keyboard.press("Enter");
  const status = page
    .locator("header")
    .getByText("Zurückgezogen", { exact: true });
  await expect(status).toBeFocused();
  await expect(trigger).toHaveCount(0);
  expect(withdrawals).toEqual([`POST /api/proposals/${PROPOSAL_ID}/withdraw`]);
  expect(
    governance.requests.filter((entry) => entry.method === "POST"),
  ).toEqual([]);
});

test("withdrawal explains the refusal and returns focus when the server rejects a stale phase", async ({
  page,
}) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: GUEST_ID, role: "gast" },
  });
  await installGovernanceRoutes(page, { initialStatus: "voting" });
  let postCount = 0;
  let release!: () => void;
  const pending = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.route(
    `**/api/proposals/${PROPOSAL_ID}/withdraw`,
    async (route) => {
      postCount += 1;
      await pending;
      await route.fulfill({ status: 409, json: { error: "conflict" } });
    },
  );
  await page.goto(`/antraege?id=${PROPOSAL_ID}`);
  const trigger = page.getByRole("button", {
    name: "Antrag zurückziehen",
    exact: true,
  });
  await trigger.click();
  try {
    await page
      .getByRole("alertdialog")
      .getByRole("button", { name: "Endgültig zurückziehen" })
      .dblclick();
    await expect(trigger).toBeDisabled();
    await expect.poll(() => postCount).toBe(1);
  } finally {
    release();
  }
  await expect(page.getByRole("alert")).toContainText("aktuellen Antragsphase");
  await expect(trigger).toBeFocused();
  expect(postCount).toBe(1);
  await expect(page.getByRole("alertdialog")).toHaveCount(0);
});

test("the link to the repealing proposal uses the shared link colour", async ({
  page,
}) => {
  await page.emulateMedia({ colorScheme: "light" });
  await mockApiResponses(page, {
    auth: { authenticated: false, role: "gast" },
  });
  await installGovernanceRoutes(page);
  await page.route(`**/api/proposals/${SECOND_PROPOSAL_ID}`, (route) =>
    route.fulfill({
      json: {
        ...sachProposal(),
        id: SECOND_PROPOSAL_ID,
        status: "accepted",
        repealed_by_proposal_id: PROPOSAL_ID,
        repealed_at: "2026-08-23T10:00:00Z",
      },
    }),
  );
  await page.goto(`/antraege?id=${SECOND_PROPOSAL_ID}`);
  // Without a shared rule the browser would fall back to its default blue.
  await expect(
    page.getByRole("link", { name: "Aufhebungsantrag öffnen" }),
  ).toHaveCSS("color", "rgb(47, 119, 109)");
});

test("a Weber who vetoed is not asked for a second veto", async ({ page }) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: WEBER_ID, role: "weber" },
  });
  await installGovernanceRoutes(page);
  await page.route(`**/api/proposals/${PROPOSAL_ID}`, (route) =>
    route.fulfill({
      json: {
        ...proposal("consent", 0),
        veto_count: 1,
        vetoes: proposal("voting", 0).vetoes,
      },
    }),
  );
  await page.goto(`/antraege?id=${PROPOSAL_ID}`);

  await expect(page.getByRole("heading", { name: "Vetos" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Veto einlegen" })).toHaveCount(
    0,
  );
});

test("applicant cannot veto or vote on the own Weber application", async ({
  page,
}) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: GUEST_ID, role: "gast" },
  });
  await installGovernanceRoutes(page, { existingApplicantId: GUEST_ID });
  await page.goto(`/antraege?id=${PROPOSAL_ID}`);

  await expect(page.getByRole("button", { name: "Veto einlegen" })).toHaveCount(
    0,
  );
  await expect(page.getByRole("button", { name: "Ja" })).toHaveCount(0);
});

test("guest can discuss but cannot veto or vote on another account's Weber application", async ({
  page,
}) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: GUEST_ID, role: "gast" },
  });
  const governance = await installGovernanceRoutes(page, {
    existingApplicantId: "another-guest",
  });
  await page.goto(`/antraege?id=${PROPOSAL_ID}`);
  await expect(
    page.getByRole("link", { name: "Gespräch öffnen" }),
  ).toBeVisible();
  await expect(page.getByTestId("proposal-withdraw-action")).toHaveCount(0);

  await expect(page.getByRole("button", { name: "Veto einlegen" })).toHaveCount(
    0,
  );
  await expect(page.getByRole("button", { name: "Ja" })).toHaveCount(0);
  await expect(
    page.getByPlaceholder("Konkreter Einwand und mögliche Lösung"),
  ).toHaveCount(0);

  expect(
    governance.requests.filter(
      (entry) =>
        entry.pathname.endsWith("/veto") || entry.pathname.endsWith("/vote"),
    ),
  ).toEqual([]);
});

test("Weber veto opens the second phase and voting uses yes greater than no without quorum", async ({
  page,
}) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: WEBER_ID, role: "weber" },
  });
  const governance = await installGovernanceRoutes(page);
  await page.goto(`/antraege?id=${PROPOSAL_ID}`);

  await page.getByTestId("veto-form").locator("summary").click();
  await page
    .getByPlaceholder("Konkreter Einwand und mögliche Lösung")
    .fill("Bitte die offene Verantwortungsfrage zuerst klären.");
  await page.getByRole("button", { name: "Veto einlegen" }).click();

  await expect(
    page.getByTestId("proposal-process-step-voting"),
  ).toHaveAttribute("aria-current", "step");
  await expect(
    page.getByText(/Es gibt keine Mindestbeteiligung/),
  ).toBeVisible();
  await page.getByRole("button", { name: "Ja" }).click();

  const veto = governance.requests.find((entry) =>
    entry.pathname.endsWith("/veto"),
  );
  expect(veto?.body).toEqual({
    reason: "Bitte die offene Verantwortungsfrage zuerst klären.",
  });
  await expect
    .poll(
      () =>
        governance.requests.find((entry) => entry.pathname.endsWith("/vote"))
          ?.body,
    )
    .toEqual({ choice: "ja" });
});
