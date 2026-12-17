// Local acceptance test. It creates projects in the selected test instance.
const { chromium } = require("playwright");
const { join } = require("node:path");
const { existsSync, mkdirSync, readFileSync } = require("node:fs");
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
        await page.locator('#new-project input[name="archive"]').setInputFiles(DC_TEST_ZIP);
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
    // Supply a later, verified edition to exercise in-place refresh on this test project.
    if (process.env.DC_TEST_UPDATE_ZIP) {
      const next=process.env.DC_TEST_UPDATE_ZIP;
      const endpoint=host+"/api/project-catalog/"+id+"/template";
      const upload=async(file)=>{
        await item.getByRole("button",{name:"업데이트",exact:true}).click();
        const dialog=page.getByRole("dialog");
        assert(await dialog.locator('input[value="archive"]').isChecked());
        await dialog.locator('input[name="archive"]').setInputFiles(file);
        const accepted=page.waitForResponse(r=>r.url()===endpoint+"/refresh?source=archive");
        await dialog.getByRole("button",{name:"업데이트 시작"}).click();
        assert.equal((await accepted).status(),202);
      };
      const verify=async(file)=>{
        assert.equal(new URL(page.url()).pathname.replace(/\/$/,""),"/projects/"+id);
        const response=await page.request.get(endpoint);
        assert.equal(response.status(),200);
        assert((await response.body()).equals(readFileSync(file)));
      };
      await upload(next);
      const duplicate=await page.request.post(endpoint+"/refresh?source=online",{headers:{origin:host}});
      assert.equal(duplicate.status(),409);
      await item.getByText(/업데이트 완료/).waitFor({timeout:120000});
      await page.reload();
      await verify(next);
      await page.screenshot({path:join(DC_TEST_OUTPUT,"updated.png")});
      await upload(DC_TEST_ZIP);
      await item.getByText(/오래된 ZIP/).waitFor();
      await verify(next);
      await upload({name:"broken.zip",mimeType:"application/zip",buffer:Buffer.from([80,75,3,4,0])});
      await item.getByText(/ZIP 검증 실패/).waitFor();
      await verify(next);
      await upload(next);
      await item.getByText(/업데이트 완료/).waitFor();
      await verify(next);
      console.log("updated, duplicate blocked, older and corrupt ZIP rejected, active edition retained");
      if (process.env.DC_TEST_UPDATE_ONLY==="1") return;
    }
    await create("","blank-"+DC_TEST_RUN,"빈 프로젝트");
    await create("knowledge","current-"+DC_TEST_RUN,"최신 지식과 기술 동향");
    await page.getByText("최신 자료 수집 중").first().waitFor();
    await page.reload();
    await page.getByText("최신 자료 수집 중").first().waitFor();
    await page.screenshot({path:join(DC_TEST_OUTPUT,"collecting.png")});
    console.log("all creation paths accepted");
  } finally { await browser.close(); }
})().catch(error=>{console.error(error);process.exitCode=1;});
