CREATE TEMP TABLE copied_sources
    (id text PRIMARY KEY, revision text NOT NULL, title text NOT NULL, body text NOT NULL, origin text);
