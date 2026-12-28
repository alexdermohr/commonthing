import { test, expect, type Page } from "@playwright/test";
import { mockApiResponses } from "./fixtures/mockApi";

test.use({
  timezoneId: "Europe/Berlin",
  viewport: { width: 360, height: 740 },
});
test("event time is a separate editable instant, not its creation time", async ({
  page,
}) => {
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: "e2e-weber", role: "weber" },
  });
  let node = {
    id: "event-timing",
    created_at: "2026-08-01T03:00:00Z",
    updated_at: "2026-08-01T03:00:00Z",
    created_by_account_id: "e2e-weber",
    tags: [],
    location: null,
  };
  await page.route("**/api/nodes**", async (route) => {
    const req = route.request(),
      path = new URL(req.url()).pathname;
    if (req.method() === "POST" && path === "/api/nodes") {
      const body = req.postDataJSON();
      expect(body.event_time).toEqual({
        start: "2027-01-21T17:00:00.000Z",
        end: "2027-01-21T18:00:00.000Z",
      });
      node = { ...node, ...body };
      return route.fulfill({ status: 201, json: node });
    }
    if (path === "/api/nodes/event-timing") {
      if (req.method() === "PUT") {
        const body = req.postDataJSON();
        expect(body.event_time).toBeNull();
        node = { ...node, ...body };
        // Rust omits None on the wire, even for an explicit null in the PUT.
        Reflect.deleteProperty(node, "event_time");
      }
      return route.fulfill({ json: node });
    }
    return route.fallback();
  });
  await page.goto("/map?compose=node");
  await page.getByLabel("Mit Kartenort").uncheck();
  await page.locator("#title").fill("Nachbarschaftstreffen");
  await page.selectOption("#nodeType", "event");
  await page.getByLabel("Beginn", { exact: true }).fill("2027-03-28T02:30");
  await expect(page.getByText(/Diese Ortszeit/)).toBeVisible();
  await page.getByLabel("Beginn", { exact: true }).fill("2027-10-31T02:30");
  await expect(page.getByText(/Diese Ortszeit/)).toBeVisible();
  await page.getByLabel("Beginn", { exact: true }).fill("2027-01-21T18:00");
  await page
    .getByLabel("Ende (optional)", { exact: true })
    .fill("2027-01-21T17:00");
  const submit = page.getByRole("button", {
    name: "Öffentlich eintragen",
    exact: true,
  });
  await expect(submit).toBeDisabled();
  await page
    .getByLabel("Ende (optional)", { exact: true })
    .fill("2027-01-21T19:00");
  await submit.click();
  await expect(page).toHaveURL(/focus=node/);
  const panel = page.getByTestId("context-panel");
  await expect(panel.getByText(/18:00.*19:00/).first()).toBeVisible();
  const more = panel.getByRole("button", { name: /Details öffnen/ });
  if (await more.isVisible()) await more.click();
  await panel.getByRole("tab", { name: "Bearbeiten", exact: true }).click();
  await panel
    .getByRole("button", { name: "Angaben ändern", exact: true })
    .click();
  await expect(panel.getByLabel("Beginn", { exact: true })).toHaveValue(
    "2027-01-21T18:00",
  );
  await panel.getByLabel("Ende (optional)", { exact: true }).fill("");
  await panel.getByLabel("Beginn", { exact: true }).fill("");
  await panel
    .getByRole("button", { name: "Änderungen speichern", exact: true })
    .click();
  await expect(panel.getByText("Termin nicht separat angegeben")).toBeVisible();
  await panel.getByRole("tab", { name: "Bearbeiten", exact: true }).click();
  await panel
    .getByRole("button", { name: "Angaben ändern", exact: true })
    .click();
  await expect(panel.getByLabel("Beginn", { exact: true })).toHaveValue("");
  await expect(
    panel.getByLabel("Ende (optional)", { exact: true }),
  ).toHaveValue("");
});

async function routePublicEvents(page: Page) {
  const base = {
    kind: "event",
    created_at: "2026-08-01T03:00:00Z",
    updated_at: "2026-08-01T03:00:00Z",
    search_visibility: "public",
    tags: [],
    location: null,
  };
  await page.route("**/api/public/nodes**", (route) =>
    route.fulfill({
      json: {
        items: [
          {
            ...base,
            id: "past-event",
            title: "Flohmarkt",
            event_time: { start: "2027-03-01T09:00:00Z" },
          },
          {
            ...base,
            id: "next-event",
            title: "Repaircafé",
            event_time: {
              start: "2027-03-12T16:00:00Z",
              end: "2027-03-12T18:00:00Z",
            },
          },
          {
            ...base,
            id: "no-time",
            title: "Ohne Termin",
            summary: "Heute geht’s los.",
          },
          { ...base, id: "tool", kind: "resource", title: "Werkzeug" },
        ],
        page: { next_cursor: null },
      },
    }),
  );
}

test("the public list names past and upcoming event times", async ({
  page,
}) => {
  await page.clock.setFixedTime(new Date("2027-03-10T12:00:00+01:00"));
  await mockApiResponses(page, {});
  await routePublicEvents(page);
  await page.goto("/commons");
  const past = page.locator("#commons-node-past-event");
  const next = page.locator("#commons-node-next-event");
  await expect(past).toContainText("Vorbei · ");
  await expect(past).toHaveAccessibleDescription(/^Vorbei · /);
  await expect(next).toContainText("12. März 2027");
  await expect(next).not.toContainText(/Vorbei|Heute|Läuft/);
  const undated = page.locator("#commons-node-no-time");
  await expect(undated.locator(".when")).toHaveText(
    "Termin nicht separat angegeben",
  );
  await expect(undated).toHaveAccessibleDescription(
    /^Termin nicht separat angegeben Heute geht’s los\./,
  );
  await expect(page.locator("#commons-node-tool .when")).toHaveCount(0);
});

test("event labels follow the clock while the list stays open", async ({
  page,
}) => {
  await page.clock.install({ time: new Date("2027-03-12T15:59:30Z") });
  await mockApiResponses(page, {});
  await routePublicEvents(page);
  await page.goto("/commons");
  const next = page.locator("#commons-node-next-event");
  await expect(next).toContainText("Heute · ");
  await page.clock.runFor(60_000);
  await expect(next).toContainText("Läuft gerade · ");
});
