"""Loopback adapter for the DualContext browser renderer."""
import asyncio
import hmac
import os
import json

import uvicorn
from crawl4ai import AsyncWebCrawler, BrowserConfig, CacheMode, CrawlerRunConfig
from crawl4ai.content_filter_strategy import PruningContentFilter
from crawl4ai.markdown_generation_strategy import DefaultMarkdownGenerator
from fastapi import FastAPI, HTTPException, Request, Response
from urllib.parse import urlsplit

app = FastAPI(docs_url=None, redoc_url=None, openapi_url=None)
bearer = ("Bearer " + os.environ.pop("DC_CRAWLER_TOKEN")).encode()
slots = asyncio.Semaphore(2)


MAX_RESPONSE = 32 * 1024 * 1024


def page_response(result):
    # Only serialize fields consumed by browser_crawl.rs. Reject huge strings
    # before encoding, then enforce the exact wire limit including JSON escapes.
    md = result.markdown
    text = md if isinstance(md, str) else (getattr(md, "fit_markdown", None)
                                          or getattr(md, "raw_markdown", None) or "")
    title = (result.metadata or {}).get("title") or ""
    links = (result.links or {}).get("internal") or []
    total = len(text) + len(title) + len(result.url or "") + len(result.redirected_url or "")
    if total > MAX_RESPONSE or len(links) > 100_000:
        raise HTTPException(413)
    internal = []
    for link in links:
        href = link.get("href")
        if isinstance(href, str):
            total += len(href)
            if total > MAX_RESPONSE:
                raise HTTPException(413)
            internal.append({"href": href})
    page = dict(success=result.success, status_code=result.status_code,
                url=result.url, redirected_url=result.redirected_url,
                markdown=text, metadata={"title": title}, links={"internal": internal})
    buf = bytearray()
    for part in json.JSONEncoder(ensure_ascii=False, separators=(",", ":")).iterencode({"results": [page]}):
        chunk = part.encode("utf8")
        if len(chunk) > MAX_RESPONSE - len(buf):
            raise HTTPException(413)
        buf.extend(chunk)
    return Response(content=bytes(buf), media_type="application/json")


@app.post("/crawl")
async def render(request: Request):
    if not hmac.compare_digest(request.headers.get("authorization", "").encode(), bearer):
        raise HTTPException(401)
    urls = (await request.json()).get("urls")
    if not isinstance(urls, list) or len(urls) != 1 or not isinstance(urls[0], str):
        raise HTTPException(400)
    url = urlsplit(urls[0])
    if url.scheme not in {"http", "https"} or not url.hostname or url.username:
        raise HTTPException(400)
    # Only accept the URL. Never deserialize caller-supplied Python classes.
    browser = BrowserConfig(headless=True, verbose=False,
                            user_agent="Mozilla/5.0 (compatible; dualcontext-crawler/1.0)")
    config = CrawlerRunConfig(
        cache_mode=CacheMode.BYPASS, page_timeout=45000, verbose=False,
        excluded_tags=["nav", "footer", "header", "aside", "form", "script", "style"],
        exclude_external_links=True,
        markdown_generator=DefaultMarkdownGenerator(
            content_filter=PruningContentFilter(threshold=0.48, threshold_type="dynamic"),
            options={"ignore_links": True, "ignore_images": True}),
    )
    async with slots, AsyncWebCrawler(config=browser) as crawler:
        result = await crawler.arun(url=urls[0], config=config)
        return await asyncio.to_thread(page_response, result)


if __name__ == "__main__":
    server = uvicorn.Server(uvicorn.Config(app, host="127.0.0.1", port=11235,
                                           loop="none", access_log=False))
    asyncio.run(server.serve())
