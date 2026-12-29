"""Korean retrieval checks using a temporary corpus and the deployed model."""
import json
import os
from pathlib import Path
import subprocess
import unicodedata

import requests

corpus = [
    ("열차 예매", "🚄 서울에서 부산까지 고속열차의 승차권을 예매할 수 있다.", "승차권은 어디서 예매하나요?", "서울에서 부산으로 가는 기차표를 사고 싶어요."),
    ("신간 대출", "도서관에서 빌린 책은 이 주일 이내에 반납해야 한다.", "도서관의 반납 기한", "빌려 온 책은 언제까지 돌려줘야 하나요?"),
    ("기상 관측", "겨울철 폭설에는 도로가 얼어붙어 차량의 미끄럼 사고가 증가한다.", "폭설로 도로가 얼면", "눈이 많이 내리면 운전이 왜 위험하죠?"),
    ("분실 신고", "신용카드를 잃어버렸다면 즉시 카드사에 결제 정지를 요청한다.", "신용카드의 결제 정지", "지갑을 분실했는데 다른 사람이 돈을 쓰지 못하게 하려면?"),
    ("검색 시스템", "𝐅 = 𝑚𝐚 🧪 한국어 형태소 분석으로 문서 검색의 정확도를 개선한다.", "한국어 형태소를 분석하는 방법", "한글로 된 글을 단어 단위로 나누어 찾는 기술은?"),
    ("화분 관리", "식물 뿌리가 썩지 않도록 흙이 마른 뒤 물을 준다.", "식물의 뿌리와 흙", "화초에 물을 너무 자주 주면 어떤 문제가 생길까요?"),
]
def quote(s):
    return "'" + s.replace("'", "''") + "'"

def vectors(inputs):
    result = requests.post("http://127.0.0.1:18180/v1/embeddings", timeout=90,
                           json={"input": inputs, "model": "embeddinggemma2:mp"})
    result.raise_for_status()
    rows = sorted(result.json()["data"], key=lambda r: r["index"])
    assert [r["index"] for r in rows] == list(range(len(inputs)))
    assert all(len(r["embedding"]) == 768 for r in rows)
    return [quote(json.dumps(r["embedding"])) + "::vector" for r in rows]

def check():
    template = Path(__file__).with_name("dataset_bm25.sql")
    if not template.exists():
        template = Path(__file__).resolve().parents[2]/"src/infra/database/workspace/dataset_bm25.sql"
    sql = template.read_text(encoding="utf8").format(
        documents_and_corpus="documents AS (SELECT * FROM ko_test), corpus AS (SELECT count(*) n,avg(length)::float8 avgdl FROM documents)",
        select="id", **{"from": "ko_test"})
    stmts = ["BEGIN", """CREATE TEMP TABLE ko_test(id bigint PRIMARY KEY, title text, body text,
                embedding vector(768), lexemes tsvector, length bigint)"""]
    docs = vectors([r[1] for r in corpus])
    queries = vectors([r[3] for r in corpus])
    for i,(title,body,_,_) in enumerate(corpus):
        stmts.append(f"INSERT INTO ko_test(id,title,body,embedding) VALUES ({i},{quote(title)},{quote(body)},{docs[i]})")
    stmts.extend(["""UPDATE ko_test SET lexemes=to_tsvector('public.korean'::regconfig,
                    public.dc_search_text(concat_ws(' ',title,body)))""",
                  "UPDATE ko_test SET length=(SELECT sum(cardinality(positions)) FROM unnest(lexemes))",
                  "PREPARE bm(text,bigint) AS " + sql])
    expected = []
    for i,(_,_,term,_) in enumerate(corpus):
        for word in [term, unicodedata.normalize("NFD",term), "🔎 "+term]:
            stmts.append(f"EXECUTE bm({quote(word)},1)")
            expected.append(("bm25",i))
        stmts.append(f"SELECT id FROM ko_test ORDER BY embedding <=> {queries[i]} LIMIT 1")
        expected.append(("vector", i))
    # A frequent head noun should not displace the compound in the title.
    stmts.extend([
        "TRUNCATE ko_test",
        """INSERT INTO ko_test(id,title,body) VALUES
           (11,'흡수합병','법인 하나가 남아 다른 법인의 권리와 의무를 승계한다.'),
           (12,'회사합병','회사가 다른 회사를 합치는 합병의 절차를 설명한다.')""",
        """UPDATE ko_test SET lexemes=to_tsvector('public.korean'::regconfig,
                public.dc_search_text(concat_ws(' ',title,body)))""",
        "UPDATE ko_test SET length=(SELECT sum(cardinality(positions)) FROM unnest(lexemes))",
        "EXECUTE bm('회사가 다른 회사를 하나로 합치는 흡수합병이란?', 1)",
        "ROLLBACK",
    ])
    expected.append(("compound", 11))
    result = subprocess.run(["psql","-XqAt","-v","ON_ERROR_STOP=1","-d",os.environ.get("PGDATABASE","dc_rust_reviewtest")],
                            input=(";\n".join(stmts)+";").encode(), stdout=subprocess.PIPE, check=True)
    rows = result.stdout.decode().splitlines()
    assert len(rows) == len(expected), len(rows)
    for kind in ("bm25","vector","compound"):
        cases = [(i, int(row.split("|")[0])) for (k,i),row in zip(expected, rows) if k == kind]
        print(kind, "top1", sum(i == actual for i,actual in cases), "/", len(cases),
              "misses", [(i,actual) for i,actual in cases if i!=actual])
    assert all(i == int(row.split("|")[0]) for (_,i),row in zip(expected, rows))

if __name__ == "__main__":
    check()
