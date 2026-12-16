FROM unclecode/crawl4ai:0.9.5@sha256:0b05666882bfb67f45d559a5b827839c54127b74aedd723f8ab338a3571b5fc9 AS crawler

FROM pgvector/pgvector:0.8.7-pg17-bookworm@sha256:b513c48566e4777cd3370451400000c78eda6a08131d68f4c31d4a76f27bd8fd AS pgvector-base

FROM pgvector-base AS korean-search-build
RUN apt-get update \
    && apt-get install -y --no-install-recommends build-essential autoconf automake libtool autotools-dev \
        "postgresql-server-dev-${PG_MAJOR}=${PG_VERSION}" \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /build

ADD --checksum=sha256:d0e0f696fc33c2183307d4eb87ec3b17845f90b81bf843bd0981e574ee3c38cb https://bitbucket.org/eunjeon/mecab-ko/downloads/mecab-0.996-ko-0.9.2.tar.gz mecab.tar.gz
RUN tar -xzf mecab.tar.gz \
    && cd mecab-0.996-ko-0.9.2 \
    && cp /usr/share/misc/config.guess /usr/share/misc/config.sub . \
    && ./configure --prefix=/usr/local --with-dicdir=/usr/local/lib/mecab/dic/mecab-ko-dic \
    && make -j"$(nproc)" && make install && ldconfig

ADD --checksum=sha256:fd62d3d6d8fa85145528065fabad4d7cb20f6b2201e71be4081a4e9701a5b330 https://bitbucket.org/eunjeon/mecab-ko-dic/downloads/mecab-ko-dic-2.1.1-20180720.tar.gz dictionary.tar.gz
RUN tar -xzf dictionary.tar.gz \
    && cd mecab-ko-dic-2.1.1-20180720 \
    && ./autogen.sh \
    && cp /usr/share/misc/config.guess /usr/share/misc/config.sub . \
    && ./configure --with-charset=utf8 --with-dicdir=/usr/local/lib/mecab/dic/mecab-ko-dic \
    && make && make install \
    && install -D /usr/local/bin/mecab /out/usr/local/bin/mecab \
    && install -D -m 644 /usr/local/etc/mecabrc /out/usr/local/etc/mecabrc \
    && mkdir -p /out/usr/local/lib \
    && cp -a /usr/local/lib/libmecab.so.* /usr/local/lib/mecab /out/usr/local/lib/

ADD --checksum=sha256:5e99c8b212e956dd6e7e803501aa9518db8209fada0aea1484ee6f1457da22cb https://codeload.github.com/i0seph/textsearch_ko/tar.gz/9ba24647ac35d7f490eae3d59f9bc75688af1056 textsearch-ko.tar.gz
RUN mkdir textsearch-ko \
    && tar -xzf textsearch-ko.tar.gz -C textsearch-ko --strip-components=1 \
    && make -C textsearch-ko -j"$(nproc)" USE_PGXS=1 \
    && make -C textsearch-ko USE_PGXS=1 DESTDIR=/out install

FROM pgvector-base AS postgres-runtime
COPY --from=korean-search-build /out/ /
RUN ldconfig \
    && printf '한국어 형태소 분석\n' | mecab | grep '^한국어[[:space:]]'

FROM postgres-runtime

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
COPY --from=artifact /commonsense /opt/dualcontext/commonsense
RUN /usr/local/bin/python3.12 -B -c 'import requests, lxml, packaging'
COPY --chmod=755 entrypoint.sh /usr/local/bin/dualcontextrust-entrypoint

ARG RUVENT_GIT_REVISION
LABEL io.dualcontextrust.ruvent-git-revision=$RUVENT_GIT_REVISION

STOPSIGNAL SIGTERM
ENTRYPOINT ["/usr/local/bin/dualcontextrust-entrypoint"]
CMD []
