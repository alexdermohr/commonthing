import { expect, test, type Page } from "@playwright/test";
import { mockApiResponses, mockListResponse } from "./fixtures/mockApi";

async function openMenu(page: Page) {
  await page.getByTestId("site-menu-trigger").click();
  return page.getByRole("navigation", { name: "Hauptmenü" });
}

async function camera(page: Page) {
  return page.evaluate(() => {
    const map = window.__TEST_MAP__!;
    const c = map.getCenter();
    return [c.lng, c.lat, map.getZoom()];
  });
}

test("fresh map has no unsolicited help; menu help closes and restores focus", async ({
  page,
}) => {
  await mockApiResponses(page);
  await page.goto("/map");
  await expect(page.getByTestId("map-welcome")).toHaveCount(0);
  await expect(
    page.getByRole("button", { name: "Karte kennenlernen" }),
  ).toHaveCount(0);
  await expect(page.getByText("Knüpfkern", { exact: true })).toBeHidden();
  const menu = await openMenu(page);
  await menu.getByText("Karte verstehen", { exact: true }).click();
  await expect(menu.locator("dl")).toBeVisible();
  for (const term of [
    "Garnrolle",
    "Knüpfkern",
    "Gesprächsring",
    "Äußere Antragsbögen",
    "Stimmstiche",
    "Fäden",
    "Farben",
  ]) {
    await expect(menu.locator("dt", { hasText: term })).toBeVisible();
  }
  await expect(menu.locator("dl")).toContainText(
    "Die Zahl am Stapel zählt Garnrollen",
  );
  await expect(menu.locator("dl")).toContainText("keinen Verfahrensstatus");
  await expect(menu.locator("dl")).toContainText("jeweiligen Antragsbogen");
  await page.keyboard.press("Escape");
  await expect(menu).toBeHidden();
  await expect(page.getByTestId("site-menu-trigger")).toBeFocused();
  await page.reload();
  await expect(page.getByTestId("map-welcome")).toHaveCount(0);
  await expect(page.getByText("Knüpfkern", { exact: true })).toBeHidden();
});

for (const viewport of [
  { width: 320, height: 640 },
  { width: 390, height: 844 },
  { width: 568, height: 320 },
  { width: 820, height: 1180 },
  { width: 1180, height: 820 },
]) {
  for (const colorScheme of ["light", "dark"] as const) {
    test(
      "menu help readable and close accessible " +
        viewport.width +
        " " +
        colorScheme,
      async ({ page }) => {
        await page.setViewportSize(viewport);
        await page.emulateMedia({ colorScheme });
        await mockApiResponses(page);
        await page.goto("/map");
        const menu = await openMenu(page);
        await menu.getByText("Karte verstehen", { exact: true }).click();
        const close = page.getByRole("button", { name: "Menü schließen" });
        const panel = page.locator(".site-menu-panel");
        const box = (await panel.boundingBox())!;
        expect(box.x).toBeGreaterThanOrEqual(0);
        expect(box.y).toBeGreaterThanOrEqual(0);
        expect(box.x + box.width).toBeLessThanOrEqual(viewport.width + 1);
        expect(box.y + box.height).toBeLessThanOrEqual(viewport.height + 1);
        const note = menu.locator(".sign-note");
        await note.scrollIntoViewIfNeeded();
        await expect(note).toBeInViewport();
        await expect(close).toBeInViewport();
        expect((await close.boundingBox())!.height).toBeGreaterThanOrEqual(44);
        await close.click();
        await expect(menu).toBeHidden();
        await expect(page.getByTestId("site-menu-trigger")).toBeFocused();
      },
    );
  }
}

test("menu navigation returns to map camera, query and filter", async ({
  page,
}) => {
  await mockApiResponses(page);
  await page.route("**/api/nodes*", async (route) => {
    await route.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify(
        mockListResponse(route.request().url(), [
          {
            id: "return-test-event",
            title: "Test Node",
            kind: "event",
            location: { lat: 53.558894813662505, lon: 10.060228407382967 },
            summary: "Test",
            tags: ["thema:natur"],
          },
        ]),
      ),
    });
  });

  await page.goto("/map");
  await page.waitForFunction(() => window.__TEST_MAP__ !== undefined);
  await page.evaluate(() =>
    window.__TEST_MAP__!.jumpTo({
      center: [10.060228407382967, 53.558894813662505],
      zoom: 14,
    }),
  );
  const before = await camera(page);
  await page.getByTestId("tool-fan-map-content").click();
  const filter = page.getByTestId("filter-overlay");
  await expect(
    filter.getByRole("checkbox", { name: "Ereignis 1", exact: true }),
  ).toBeVisible();
  await filter
    .getByRole("checkbox", { name: "Ereignis 1", exact: true })
    .check();
  await page.getByTestId("tool-fan-find").click();
  await page.getByRole("combobox", { name: "Suchbegriff" }).fill("Test Node");
  const menu = await openMenu(page);
  await menu.getByRole("link", { name: "Einstellungen", exact: true }).click();
  await expect(page).toHaveURL(/\/settings$/);
  // Back would lead to the map as well, so only the named link is offered.
  await expect(
    page.getByRole("button", { name: "Zurück", exact: true }),
  ).toHaveCount(0);
  const subMenu = await openMenu(page);
  await expect(
    subMenu.getByRole("link", { name: "Einstellungen", exact: true }),
  ).toHaveAttribute("aria-current", "page");
  await page.getByRole("button", { name: "Menü schließen" }).click();
  await page.getByRole("link", { name: "Zur Karte", exact: true }).click();
  await expect(page).toHaveURL(/\/map$/);
  await page.waitForFunction(() => window.__TEST_MAP__ !== undefined);
  await expect.poll(() => camera(page)).toEqual(before);
  await expect(page.getByRole("combobox", { name: "Suchbegriff" })).toHaveValue(
    "Test Node",
  );
  await page.getByTestId("tool-fan-map-content").click();
  await expect(
    filter.getByRole("checkbox", { name: "Ereignis 1", exact: true }),
  ).toBeChecked();
});

test("secondary pages share menu and safe direct-entry return", async ({
  page,
}) => {
  await mockApiResponses(page);
  await page.goto("/settings");
  let menu = await openMenu(page);
  await menu.getByRole("link", { name: "Einträge", exact: true }).click();
  await expect(page).toHaveURL(/\/commons$/);
  menu = await openMenu(page);
  await menu
    .getByRole("link", { name: "Anträge und Entscheidungen", exact: true })
    .click();
  await expect(page).toHaveURL(/\/antraege$/);
  await page.getByRole("button", { name: "Zurück", exact: true }).click();
  await expect(page).toHaveURL(/\/commons$/);
  await page.getByRole("button", { name: "Zurück", exact: true }).click();
  await expect(page).toHaveURL(/\/settings$/);
  await expect(
    page.getByRole("button", { name: "Zurück", exact: true }),
  ).toHaveCount(0);
  await page.getByRole("link", { name: "Zur Karte", exact: true }).click();
  await expect(page).toHaveURL(/\/map$/);
});

test("first visit leaves both marker types directly clickable", async ({
  page,
}) => {
  await mockApiResponses(page);
  await page.goto("/map");
  await page.waitForFunction(() => window.__TEST_MAP__ !== undefined);
  await page.evaluate(() =>
    window.__TEST_MAP__!.jumpTo({
      center: [10.060228407382967, 53.558894813662505],
      zoom: 14,
    }),
  );
  for (const category of ["node", "account"]) {
    const marker = page
      .locator('.map-marker[data-marker-category="' + category + '"]')
      .first();
    await expect(marker).toBeVisible();
    await marker.click();
    await expect(page.getByTestId("context-panel")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("context-panel")).toBeHidden();
  }
});

test("existing anonymous contribution and cancellation do not show general help", async ({
  page,
}) => {
  await mockApiResponses(page);
  await page.goto("/map");
  await page.getByTestId("tool-fan-weave").click();
  await expect(page).toHaveURL(/\/login/);
  await expect(page.getByTestId("login-page")).toBeVisible();
  await page.goBack();
  await expect(page.getByTestId("map-welcome")).toHaveCount(0);
  await expect(page.getByTestId("node-offer-prompt")).toHaveCount(0);
});

test("deep-linked search and storage failure do not introduce a help overlay", async ({
  page,
}) => {
  await page.addInitScript(() => {
    Storage.prototype.getItem = () => {
      throw new Error("storage unavailable");
    };
    Storage.prototype.setItem = () => {
      throw new Error("storage unavailable");
    };
  });
  await mockApiResponses(page);
  await page.goto("/map?lens=search");
  await expect(page.getByTestId("search-overlay")).toBeVisible();
  await expect(page.getByTestId("map-welcome")).toHaveCount(0);
});

test("explicit map return restores the selected entity and its working camera", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1180, height: 820 });
  await mockApiResponses(page);
  await page.goto("/map");
  await page.waitForFunction(() => window.__TEST_MAP__ !== undefined);
  await page.evaluate(() =>
    window.__TEST_MAP__!.jumpTo({
      center: [10.060228407382967, 53.558894813662505],
      zoom: 14,
    }),
  );
  const marker = page
    .locator('.map-marker[data-marker-category="node"]')
    .first();
  await expect(marker).toBeVisible();
  await marker.click();
  const panel = page.getByTestId("context-panel");
  await expect(panel).toBeVisible();
  const entityTitle = await panel.locator("h3").first().textContent();
  expect(entityTitle).toBeTruthy();
  // Set a non-default working camera after selecting the object.
  await page.evaluate(() =>
    window.__TEST_MAP__!.jumpTo({ center: [10.061, 53.559], zoom: 14.5 }),
  );
  const before = await camera(page);
  await (await openMenu(page))
    .getByRole("link", { name: "Einstellungen", exact: true })
    .click();
  await expect(page).toHaveURL(/\/settings$/);
  await page.getByRole("link", { name: "Zur Karte", exact: true }).click();
  await expect(page).toHaveURL(/\/map$/);
  await page.waitForFunction(() => window.__TEST_MAP__ !== undefined);
  await expect.poll(() => camera(page)).toEqual(before);
  await expect(panel).toBeVisible();
  await expect(panel.locator("h3").first()).toHaveText(entityTitle!);
});

test("menu Escape and a cancelled leave preserve a typed node draft", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1180, height: 820 });
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: "draft-test", role: "weber" },
  });
  await page.goto("/map");
  await page.getByTestId("tool-fan-weave").click();
  const panel = page.getByTestId("context-panel");
  const title = panel.getByLabel("Name");
  await title.fill("Nicht gespeicherter Knoten");
  await openMenu(page);
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("site-menu-trigger")).toBeFocused();
  await expect(title).toHaveValue("Nicht gespeicherter Knoten");
  let confirmations = 0;
  page.once("dialog", async (dialog) => {
    expect(dialog.type()).toBe("confirm");
    expect(dialog.message()).toContain("Ungespeicherten Entwurf");
    confirmations++;
    await dialog.dismiss();
  });
  await (await openMenu(page))
    .getByRole("link", { name: "Einstellungen", exact: true })
    .click();
  await expect.poll(() => confirmations).toBe(1);
  await expect(page).toHaveURL(/\/map$/);
  await expect(title).toHaveValue("Nicht gespeicherter Knoten");
  page.once("dialog", async (dialog) => {
    confirmations++;
    await dialog.accept();
  });
  await (await openMenu(page))
    .getByRole("link", { name: "Einstellungen", exact: true })
    .click();
  await expect(page).toHaveURL(/\/settings$/);
  expect(confirmations).toBe(2);
  await page.getByRole("link", { name: "Zur Karte", exact: true }).click();
  await expect(page).toHaveURL(/\/map$/);
  await expect(panel).toBeHidden();
});

test("settings menu anchors remain below the shared sticky header", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1180, height: 820 });
  await mockApiResponses(page, {
    auth: { authenticated: true, account_id: "anchor-test", role: "weber" },
  });
  await page.goto("/map");
  await (await openMenu(page))
    .getByRole("link", { name: "Meine Gemeinschaften", exact: true })
    .click();
  await expect(page).toHaveURL(/\/settings#meine-gemeinschaften$/);
  const nav = page.getByRole("banner", { name: "Seitennavigation" });
  const target = page.locator("#meine-gemeinschaften");
  await expect(target).toBeVisible();
  await expect
    .poll(
      async () =>
        (await target.boundingBox())!.y -
        ((await nav.boundingBox())!.y + (await nav.boundingBox())!.height),
    )
    .toBeGreaterThanOrEqual(-1);
  await page.getByTestId("build-diagnostics-link").click();
  await expect(page).toHaveURL(/\/build$/);
  await page.getByRole("button", { name: "Zurück", exact: true }).click();
  await expect(page).toHaveURL(/\/settings#meine-gemeinschaften$/);
});

async function returnThroughSettings(page: Page) {
  await (await openMenu(page))
    .getByRole("link", { name: "Einstellungen", exact: true })
    .click();
  await expect(page).toHaveURL(/\/settings$/);
}

for (const variant of [
  "nongeographic",
  "outside",
  "revoked",
  "superseded",
] as const) {
  test("return resolves absent node: " + variant, async ({ page }) => {
    await page.setViewportSize({ width: 1180, height: 820 });
    await mockApiResponses(page);
    const saved = {
      id: "return-outside-node",
      title: "Original selection",
      kind: "event",
      location: variant === "outside" ? { lat: 53.55, lon: 10.05 } : null,
      summary: "Old selection",
      tags: [],
      modules: [],
      created_at: "2025-01-01T12:00:00Z",
      updated_at: "2025-01-01T12:00:00Z",
    };
    const nearby = {
      ...saved,
      id: "return-nearby-node",
      title: "New selection",
      location: { lat: 53.5589, lon: 10.06 },
    };
    let returning = false;
    let lookups = 0;
    let release!: () => void;
    const pending = new Promise<void>((resolve) => {
      release = resolve;
    });
    await page.route(/\/api\/nodes(?:[/?]|$)/, async (route) => {
      const url = new URL(route.request().url());
      if (url.pathname === "/api/nodes/" + saved.id) {
        if (returning) lookups++;
        if (returning && variant === "superseded") await pending;
        if (returning && variant === "revoked") {
          await route.fulfill({ status: 404, json: { error: "not found" } });
        } else {
          await route.fulfill({
            json: {
              ...saved,
              title: returning ? "Fresh authorized selection" : saved.title,
            },
          });
        }
        return;
      }
      if (url.pathname === "/api/nodes/" + nearby.id) {
        await route.fulfill({ json: nearby });
        return;
      }
      if (url.pathname === "/api/nodes") {
        await route.fulfill({
          json: mockListResponse(
            route.request().url(),
            !returning && saved.location ? [saved, nearby] : [nearby],
          ),
        });
        return;
      }
      await route.fallback();
    });
    await page.goto("/map?focus=node:" + saved.id);
    const panel = page.getByTestId("context-panel");
    await expect(panel.locator("h3").first()).toHaveText(saved.title);
    await page.waitForFunction(() => window.__TEST_MAP__ !== undefined);
    await page.evaluate(() =>
      window.__TEST_MAP__!.jumpTo({ center: [10.06, 53.5589], zoom: 15 }),
    );
    const before = await camera(page);
    await returnThroughSettings(page);
    returning = true;
    const lookup = page.waitForRequest(
      (request) => new URL(request.url()).pathname === "/api/nodes/" + saved.id,
    );
    const missing =
      variant === "revoked"
        ? page.waitForResponse(
            (response) =>
              new URL(response.url()).pathname === "/api/nodes/" + saved.id &&
              response.status() === 404,
          )
        : undefined;
    await page.getByRole("link", { name: "Zur Karte", exact: true }).click();
    await expect(page).toHaveURL(/\/map$/);
    await lookup;
    await page.waitForFunction(() => window.__TEST_MAP__ !== undefined);
    await expect.poll(() => camera(page)).toEqual(before);
    if (variant === "revoked") {
      await missing;
      await page.evaluate(
        () =>
          new Promise<void>((resolve) =>
            requestAnimationFrame(() => requestAnimationFrame(() => resolve())),
          ),
      );
      await expect(panel).toBeHidden();
    } else if (variant === "superseded") {
      try {
        const marker = page
          .locator('.map-marker[data-marker-category="node"]')
          .first();
        await expect(marker).toBeVisible();
        await marker.click();
        await expect(panel.locator("h3").first()).toHaveText(nearby.title);
      } finally {
        release();
      }
      await expect(panel.locator("h3").first()).toHaveText(nearby.title);
    } else {
      await expect(panel.locator("h3").first()).toHaveText(
        "Fresh authorized selection",
      );
      await expect.poll(() => camera(page)).toEqual(before);
    }
    expect(lookups).toBeGreaterThan(0);
  });
}

for (const lens of ["search", "filter"] as const) {
  test(
    "return preserves selected node and active " + lens,
    async ({ page }) => {
      await page.setViewportSize({ width: 1180, height: 820 });
      await mockApiResponses(page);
      const node = {
        id: "return-lens-node",
        title: "Selected with active lens",
        kind: "event",
        location: { lat: 53.5589, lon: 10.06 },
        summary: "Selection remains available",
        tags: [],
        modules: [],
        created_at: "2025-01-01T12:00:00Z",
        updated_at: "2025-01-01T12:00:00Z",
      };
      await page.route(/\/api\/nodes(?:[/?]|$)/, async (route) => {
        const url = new URL(route.request().url());
        if (url.pathname === "/api/nodes/" + node.id)
          await route.fulfill({ json: node });
        else if (url.pathname === "/api/nodes")
          await route.fulfill({
            json: mockListResponse(route.request().url(), [node]),
          });
        else await route.fallback();
      });
      await page.goto("/map");
      await page.waitForFunction(() => window.__TEST_MAP__ !== undefined);
      await page.evaluate(() =>
        window.__TEST_MAP__!.jumpTo({ center: [10.06, 53.5589], zoom: 14 }),
      );
      const marker = page
        .locator('.map-marker[data-marker-category="node"]')
        .first();
      await expect(marker).toBeVisible();
      await marker.click();
      const panel = page.getByTestId("context-panel");
      await expect(panel.locator("h3").first()).toHaveText(node.title);
      const query = page.getByRole("combobox", { name: "Suchbegriff" });
      const checkbox = page
        .getByTestId("filter-overlay")
        .getByRole("checkbox", { name: "Ereignis 1", exact: true });
      if (lens === "search") {
        await page.getByTestId("tool-fan-find").click();
        await query.fill("preserved query");
      } else {
        await page.getByTestId("tool-fan-map-content").click();
        await checkbox.check();
      }
      await returnThroughSettings(page);
      await page.getByRole("link", { name: "Zur Karte", exact: true }).click();
      await expect(page).toHaveURL(/\/map$/);
      await expect(panel.locator("h3").first()).toHaveText(node.title);
      if (lens === "search") {
        await expect(query).toBeVisible();
        await expect(query).toHaveValue("preserved query");
      } else {
        await expect(checkbox).toBeVisible();
        await expect(checkbox).toBeChecked();
      }
    },
  );
}
