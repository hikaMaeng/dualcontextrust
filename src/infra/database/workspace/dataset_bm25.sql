WITH input AS MATERIALIZED (
    SELECT array_agg(term) AS terms,
           string_agg(array_to_tsvector(ARRAY[term])::text, ' | ')::tsquery AS query
    FROM unnest(tsvector_to_array(to_tsvector('public.korean'::regconfig, public.dc_search_text($1)))) AS terms(term)
), {documents_and_corpus}, matches AS MATERIALIZED (
    SELECT d.id, d.length, token.lexeme AS term, cardinality(token.positions) AS tf
    FROM input JOIN documents AS d ON d.lexemes @@ input.query
    CROSS JOIN LATERAL unnest(d.lexemes) AS token
    WHERE token.lexeme = ANY(input.terms)
), term_counts AS (
    SELECT term, count(*) AS df FROM matches GROUP BY term
), scores AS (
    -- Okapi BM25 with positive IDF, k1 = 1.2 and b = 0.75.
    SELECT m.id, sum(ln(1 + (n - df + 0.5) / (df + 0.5))::float8
           * (m.tf * 2.2) / (m.tf + 1.2 * (0.25 + 0.75 * m.length / NULLIF(avgdl, 0)))) AS score
    FROM matches AS m JOIN term_counts USING (term) CROSS JOIN corpus
    WHERE m.tf > 0
    GROUP BY m.id
    ORDER BY score DESC, m.id
    LIMIT GREATEST($2::bigint,32)
)
SELECT {select}, scores.score
FROM scores JOIN {from} USING (id)
-- MeCab splits Korean compounds. Keep BM25 scores intact and rerank a
-- bounded candidate set for exact titles with or without a case particle.
ORDER BY scores.score * CASE WHEN char_length(title::text) BETWEEN 3 AND 32
    AND normalize(title::text, NFC) COLLATE "C" ~ '^[가-힣]+$'
    AND EXISTS (
        SELECT FROM regexp_split_to_table(public.dc_search_text($1) COLLATE "C", '[^가-힣A-Za-z0-9]+') w
        WHERE starts_with(w, normalize(title::text, NFC))
          AND substr(w, char_length(normalize(title::text, NFC)) + 1) IN (
              '', '이란', '란', '이라는', '라는', '인가요', '인가', '은', '는', '이', '가',
              '을', '를', '의', '에', '에서', '으로', '로', '과', '와', '도', '만', '부터', '까지')
    ) THEN 2.0 ELSE 1.0 END DESC, scores.score DESC, id
LIMIT $2
