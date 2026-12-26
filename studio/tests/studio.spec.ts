import { expect, test } from "@playwright/test";

test("landing page renders interactive sections and deep-links to studio", async ({ page }) => {
  await page.goto("/");
  await expect(page.getByRole("heading", { level: 1 })).toBeVisible();

  // Toggle byte-layout inspector between ERGP and ERGW
  await page.getByRole("button", { name: /ERGW/i }).click();
  await expect(page.getByText(/36-byte/i).first()).toBeVisible();

  // Switch ErgoQL showcase tab and check Open in Studio link
  await page.getByRole("button", { name: "Profile Plan" }).click();
  await expect(page.getByText(/PROFILE MATCH/)).toBeVisible();
  await expect(page.getByRole("link", { name: /Open in Studio/i })).toHaveAttribute(
    "href",
    /\/studio\/\?q=/,
  );

  // Navigate to /studio/
  await page.getByRole("link", { name: /Launch Studio/i }).first().click();
  await expect(page).toHaveURL(/\/studio\/?$/);
  await expect(page.getByText("Graph intelligence, engineered cleanly.")).toBeVisible();
});

test("studio switches across all 10 screens and opens accessible command palette", async ({ page }) => {
  await page.goto("/studio/");
  await expect(page.getByText("Offline").first()).toBeVisible();

  const navLabels = [
    "Query",
    "Explorer",
    "Schema",
    "Metrics",
    "Import/Export",
    "Txns",
    "Algorithms",
    "Backup",
    "Settings",
    "Overview",
  ];
  for (const label of navLabels) {
    await page
      .getByRole("navigation", { name: "Primary navigation" })
      .getByRole("button", { name: label })
      .click();
  }
  await expect(page.getByText("Starter ErgoQL Queries")).toBeVisible();

  await page.keyboard.press("Control+k");
  await expect(page.getByRole("dialog", { name: "Command palette" })).toBeVisible();
  await expect(page.getByPlaceholder("Jump to screen or run an action…")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog", { name: "Command palette" })).toBeHidden();
});

test("architecture graph supports keyboard traversal with reduced motion", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.setViewportSize({ width: 360, height: 820 });
  await page.goto("/");

  const graph = page.getByRole("region", { name: "Architecture graph" });
  const ergoqlNode = graph.getByRole("button", { name: "ErgoQL", exact: true });
  await ergoqlNode.focus();
  await page.keyboard.press("Enter");
  await expect(ergoqlNode).toHaveAttribute("aria-pressed", "true");
  await expect(graph.getByText(/parses graph patterns/i)).toBeVisible();

  await graph.getByRole("button", { name: "Run traversal" }).click();
  await expect(graph.getByText(/reached 7 modules/i)).toBeVisible();
  await graph.getByRole("button", { name: "Reset traversal" }).click();
  await expect(graph.getByText(/parses graph patterns/i)).toBeVisible();
});
