"""Loopback adapter for the DualContext browser renderer."""
import asyncio
import hmac
import os

import uvicorn
from crawl4ai import AsyncWebCrawler, BrowserConfig, CacheMode, CrawlerRunConfig
from crawl4ai.content_filter_strategy import PruningContentFilter
from crawl4ai.markdown_generation_strategy import DefaultMarkdownGenerator
from fastapi import FastAPI, HTTPException, Request
from urllib.parse import urlsplit

app = FastAPI(docs_url=None, redoc_url=None, openapi_url=None)
bearer = ("Bearer " + os.environ.pop("DC_CRAWLER_TOKEN")).encode()
slots = asyncio.Semaphore(2)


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
        return {"results": [result.model_dump(mode="json", include={
            "success", "status_code", "url", "redirected_url", "metadata", "links", "markdown"
        })]}


if __name__ == "__main__":
    server = uvicorn.Server(uvicorn.Config(app, host="127.0.0.1", port=11235,
                                           loop="none", access_log=False))
    asyncio.run(server.serve())
