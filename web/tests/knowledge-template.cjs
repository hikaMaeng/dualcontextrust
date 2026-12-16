// Local acceptance test. It creates projects in the selected test instance.
const { chromium } = require("playwright");
const { join } = require("node:path");
const { existsSync, mkdirSync } = require("node:fs");
const assert = require("node:assert/strict");
const { DC_TEST_EMAIL, DC_TEST_PASSWORD, DC_TEST_ZIP, DC_TEST_OUTPUT, DC_TEST_RUN } = process.env;
const host = "http://127.0.0.1:18093";
assert(DC_TEST_EMAIL && DC_TEST_PASSWORD && existsSync(DC_TEST_ZIP) && /^[a-z0-9]+$/.test(DC_TEST_RUN));
mkdirSync(DC_TEST_OUTPUT, {recursive:true});
(async()=>{
  const browser = await chromium.launch({headless:true});
  try {
    const page = await browser.newPage({locale:"ko-KR",viewport:{width:1230,height:930}});
    page.setDefaultTimeout(20000);
    await page.goto(host+"/#new-project");
    await page.locator('input[name="email"]').fill(DC_TEST_EMAIL);
    await page.locator('input[name="password"]').fill(DC_TEST_PASSWORD);
    await page.locator('form button[type="submit"]').first().click();
    await page.getByText("프로젝트 생성 템플릿").waitFor();
    const create = async (type,id,name) => {
      await page.goto(host+"/#new-project");
      await page.locator('input[name="template"][value="'+type+'"]').check();
      if(type==="archive") {
        await page.locator('input[name="archive"]').setInputFiles(DC_TEST_ZIP);
        await page.locator('input[name="textOnly"]').check();
      }
      await page.locator('input[name="id"]').fill(id);
      await page.locator('input[name="name"]').fill(name);
      if(type==="knowledge") await page.screenshot({path:join(DC_TEST_OUTPUT,"new-project.png")});
      const accepted=page.waitForResponse(r=>r.url().includes("/api/project-catalog") && r.request().method()==="POST");
      await page.locator('#new-project button[type="submit"]').click();
      const response=await accepted;
      assert.equal(response.status(),202);
      await page.waitForURL(url=>url.pathname.replace(/\/$/,"")==="/projects/"+id);
      console.log(id,response.status());
    };
    const id="offline-"+DC_TEST_RUN;
    await create("archive",id,"폐쇄망 지식 자료");
    const item=page.locator('li[data-testid="project-identity"]');
    await item.getByText("ZIP",{exact:true}).waitFor({timeout:120000});
    await page.reload();
    await item.getByText("ZIP",{exact:true}).waitFor();
    const download=page.waitForEvent("download");
    await item.getByText("ZIP",{exact:true}).click();
    await (await download).saveAs(join(DC_TEST_OUTPUT,"exported.zip"));
    await page.screenshot({path:join(DC_TEST_OUTPUT,"offline-project.png")});
    await create("","blank-"+DC_TEST_RUN,"빈 프로젝트");
    await create("knowledge","current-"+DC_TEST_RUN,"최신 지식과 기술 동향");
    await page.getByText("최신 자료 수집 중").first().waitFor();
    await page.reload();
    await page.getByText("최신 자료 수집 중").first().waitFor();
    await page.screenshot({path:join(DC_TEST_OUTPUT,"collecting.png")});
    console.log("all creation paths accepted");
  } finally { await browser.close(); }
})().catch(error=>{console.error(error);process.exitCode=1;});
