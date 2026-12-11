WITH input AS MATERIALIZED (
    SELECT array_agg(term) AS terms,
           string_agg(array_to_tsvector(ARRAY[term])::text, ' | ')::tsquery AS query
    FROM unnest(tsvector_to_array(to_tsvector('public.korean'::regconfig, $1))) AS terms(term)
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
    LIMIT $2
)
SELECT {select}, scores.score
FROM scores JOIN {from} USING (id)
ORDER BY scores.score DESC, id
