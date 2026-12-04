ARG DC_POSTGRES_IMAGE=ai4-lab/pgvector-ko:pg17
FROM unclecode/crawl4ai:0.9.5@sha256:0b05666882bfb67f45d559a5b827839c54127b74aedd723f8ab338a3571b5fc9 AS crawler

FROM ${DC_POSTGRES_IMAGE}

RUN apt-get update \
    && apt-get install -y --no-install-recommends git ca-certificates poppler-utils python3-venv \
    && python3 -m venv /opt/dualcontext/parsers \
    && /opt/dualcontext/parsers/bin/pip install --no-cache-dir --only-binary=:all: pyarrow==22.0.0 \
    && rm -rf /var/lib/apt/lists/*

RUN /opt/dualcontext/parsers/bin/pip install --no-cache-dir --only-binary=:all: tokenizers==0.22.2

RUN apt-get update \
    && apt-get install -o Dpkg::Options::=--force-unsafe-io -y --no-install-recommends redis-server supervisor libglib2.0-0 libnspr4 libnss3 libatk1.0-0 \
       libatk-bridge2.0-0 libdbus-1-3 libcups2 libxcb1 libxkbcommon0 libasound2 libgbm1 libx11-6 libxext6 \
       libcairo2 libpango-1.0-0 libudev1 libxcomposite1 libxdamage1 libxfixes3 libxrandr2 libatspi2.0-0 \
       libxml2 libxslt1.1 libgomp1 fonts-liberation fonts-noto-cjk \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --uid 65531 --create-home --home-dir /var/lib/crawl4ai --shell /usr/sbin/nologin appuser \
    && install -d -o appuser -g appuser /var/lib/redis /var/log/redis

COPY --from=crawler /usr/local/bin/python3.12 /usr/local/bin/gunicorn /usr/local/bin/
COPY --from=crawler /usr/local/lib/libpython3.12.so.1.0 /usr/local/lib/
COPY --from=crawler /usr/local/lib/python3.12 /usr/local/lib/python3.12
COPY --from=crawler /app /app
COPY --from=crawler /home/appuser/.cache/ms-playwright/chromium-1248 /opt/crawl4ai-browser/chromium-1248
COPY --from=crawler /home/appuser/.cache/ms-playwright/chromium_headless_shell-1248 /opt/crawl4ai-browser/chromium_headless_shell-1248
COPY --chmod=755 crawler.sh /usr/local/bin/dualcontextrust-crawler
RUN ldconfig && /usr/local/bin/python3.12 -c 'import crawl4ai, redis, uvicorn' \
    && /usr/bin/supervisord --version

ENV PATH=/opt/dualcontext/parsers/bin:$PATH

COPY --from=artifact --chmod=755 /dualcontextrust /usr/local/bin/dualcontextrust
COPY --from=artifact /workspace-ui /opt/dualcontext/workspace-ui
COPY --chmod=755 entrypoint.sh /usr/local/bin/dualcontextrust-entrypoint

ARG RUVENT_GIT_REVISION
LABEL io.dualcontextrust.ruvent-git-revision=$RUVENT_GIT_REVISION

STOPSIGNAL SIGTERM
ENTRYPOINT ["/usr/local/bin/dualcontextrust-entrypoint"]
CMD []
