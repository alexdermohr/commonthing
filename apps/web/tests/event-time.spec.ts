import { test, expect } from "@playwright/test";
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
  await panel.getByRole("button", { name: "Bearbeiten", exact: true }).click();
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
  await panel.getByRole("button", { name: "Bearbeiten", exact: true }).click();
  await expect(panel.getByLabel("Beginn", { exact: true })).toHaveValue("");
  await expect(
    panel.getByLabel("Ende (optional)", { exact: true }),
  ).toHaveValue("");
});
