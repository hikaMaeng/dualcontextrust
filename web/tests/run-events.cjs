// Only launched against the disposable database from scripts/native/test_runtime.py.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const { chromium } = require("playwright");

const [base, name] = process.argv.slice(2);
assert(/^http:\/\/127\.0\.0\.1:\d+$/.test(base));
assert(/^dc-native-test-[a-f0-9]{12}$/.test(name));
assert(process.env.DC_TEST_PASSWORD);

function sql(db, statement) {
  execFileSync("docker", ["exec", "-u", "postgres", name, "psql", "-XAtq", "-v",
    "ON_ERROR_STOP=1", "-d", db, "-c", statement]);
}

async function verify(browser) {
  const page = await browser.newPage();
  page.setDefaultTimeout(10000);
  const requests = [], errors = [];
  page.on("pageerror", error => errors.push(error.message));
  page.on("request", request => requests.push(new URL(request.url()).pathname));
  page.on("response", res => {
    if (res.status() >= 400 && !res.url().endsWith("/auth/session") && !res.url().includes("/nodes/"))
      errors.push([res.status(), res.url()]);
  });
  const root = base + "/projects/default";
  const admin = root + "/api/admin";
  const post = async (path, data = {}) => {
    const res = await page.request.post(admin + path, { data, headers: { Origin: base } });
    assert(res.ok(), `${path}: ${res.status()}`);
    return res.json();
  };
  try {
    await page.goto(root + "#runs");
    await page.locator("input[name=email]:visible").fill("test@example.invalid");
    await page.locator("input[name=password]:visible").fill(process.env.DC_TEST_PASSWORD);
    await page.locator("button[type=submit]:visible").click();
    await page.getByTestId("run-total").waitFor();
    await page.waitForTimeout(350);
    const idle = requests.length;
    await page.waitForTimeout(6100);
    assert.deepEqual(requests.slice(idle), []);
    console.log("Idle OK");
    const changed = page.waitForResponse(res => res.url() === base + "/api/project-catalog");
    sql("dualcontext_control", "UPDATE dc_project_registry SET name='Live catalog' WHERE id='default'");
    await changed;
    await page.getByText("Live catalog", { exact: false }).first().waitFor();
    const { runId } = await post("/augment", { query: "Chrome event check", effort: "light", size: "small" });
    assert(Number.isSafeInteger(runId));
    const row = page.locator(`[data-run-id="${runId}"]`);
    await row.waitFor();
    assert.equal(await row.getAttribute("data-status"), "running");
    await row.click();
    await page.locator('[data-testid=run-detail][data-status=running]').waitFor();
    await page.locator('svg [data-node-id="classic"]').first().click();
    await page.getByTestId("run-node-classic-context").waitFor();
    await page.getByTestId("run-node-doc-loading").waitFor({ state: "hidden" });
    const nodeUrl = admin + "/runs/" + runId + "/nodes/classic";
    const initialDocs = requests.filter(path => nodeUrl.endsWith(path)).length;
    for (const version of ["first", "second"]) {
      const updated = page.waitForResponse(res => res.url() === nodeUrl && res.ok());
      sql("dc_rust_default", `UPDATE dc_admin_runs SET activity = jsonb_build_object(
        'research',jsonb_build_object('at',clock_timestamp(),'nodes',jsonb_build_object('classic',
          jsonb_build_object('key','classic','at','${version}','calls','[]'::jsonb)))) WHERE number=${runId}`);
      assert.equal((await (await updated).json()).at, version);
    }
    assert.equal(requests.filter(path => nodeUrl.endsWith(path)).length - initialDocs, 2);
    await post(`/runs/${runId}/cancel`);
    await page.locator('[data-testid=run-detail][data-status=error]').waitFor();
    await page.goBack();
    await row.waitFor();
    assert.equal(await row.getAttribute("data-status"), "error");
    const deleted = await page.request.delete(admin + "/runs/" + runId, { headers: { Origin: base } });
    assert(deleted.ok());
    await row.waitFor({ state: "detached" });
    assert.deepEqual(errors, []);
    console.log(JSON.stringify({ chrome: browser.version(), idleMs: 6100, idleRequests: 0, runId,
      catalog: "updated", nodeVersions: 2, states: ["running", "error", "deleted"], errors }));
  } catch (error) {
    console.error(error.message);
    console.error({ errors, requests: requests.slice(-18), page: (await page.locator("body").innerText()).slice(0, 400) });
    throw error;
  }
}

(async () => {
  const browser = await chromium.launch({ channel: "chrome", headless: true });
  try { await verify(browser); } finally { await browser.close(); }
})().catch(error => { console.error(error); process.exitCode = 1; });
