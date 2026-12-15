"""Synthetic Korean cases. Send only query and documents to the system under test."""

import re
import unicodedata
from dataclasses import dataclass


@dataclass(frozen=True)
class Domain:
    name: str
    service: str
    limit: str
    unit: str
    duration: str
    group: str
    event: str


DOMAINS = (
    Domain("cloud", "구름뜰", "동시 접속", "명", "세션 대기", "연구실", "작업 처리"),
    Domain("logistics", "산들길", "하루 집하", "건", "상차 대기", "협동조합", "화물 분류"),
    Domain("learning", "별샘", "강좌 등록", "명", "수강 상담", "야간반", "과제 검토"),
    Domain("culture", "달마루", "단체 관람", "명", "해설 진행", "초청 단체", "입장 심사"),
)
FAMILIES = ("simple", "parallel", "sequential", "principle", "exception", "abstain")


def _case(family, domain, index, variant):
    d = domain
    key = f"{family}-{d.name}-{variant + 1}"
    service = f"{d.service} {('동백', '수련', '채송화', '목련', '민들레')[variant]}센터"
    limit = f"{d.limit} 한도"
    value = f"{23 + (index * 13 + variant * 7) % 37}{d.unit}"
    duration = f"{11 + (index * 7 + variant * 3) % 29}분"
    old = f"{67 + (index * 11 + variant * 3) % 31}{d.unit}"
    delay = f"{47 + (index * 3 + variant * 5) % 23}분"
    main = f"{service} 정규 운영 시 {limit}는 {value}이다."
    other = f"{service} 시범 운영 시 {limit}는 {old}이다."
    wait = f"{service} 정규 운영 시 {d.duration} 시간은 {duration}이다."
    trial = f"{service} 시범 운영 시 {d.duration} 시간은 {delay}이다."
    facts, expected, traps = [], [], []
    if family == "simple":
        query = (
            f"정규 운영 중인 {service}의 {limit}는 얼마인가요?",
            f"{service} 정규 운영 기준으로 {limit}가 궁금합니다.",
            f"{service}의 {limit}를 정규 운영 기준으로 알려 주세요.",
            f"{service}의 정규 운영 규정은 {d.limit} 규모를 최대 얼마로 정했나요?",
            f"시범 기간이 끝난 {service}에서 정규 운영에 적용할 {limit}는?",
        )[variant]
        docs = [main, other, wait]
        facts, expected, traps = [[d.limit, value]], [value], [old]
    elif family == "parallel":
        query = (
            f"{service}의 정규 운영 기준으로 {limit}와 {d.duration} 시간을 각각 알려 주세요.",
            f"{service} 정규 운영 시 {limit}는 얼마인가요? {service} 정규 운영 시 {d.duration} 시간은 몇 분인가요?",
            f"정규 운영에 들어간 {service}에서 {d.duration} 시간과 {limit}는 어떻게 되나요?",
            f"{service}의 {limit}는 얼마이고 {d.duration}에는 몇 분을 배정하나요? 정규 운영 기준으로 답해 주세요.",
            f"{service} 정규 운영 안내문에 넣을 {d.duration} 시간과 {limit}를 찾아 주세요.",
        )[variant]
        docs = [main, other, wait, trial]
        facts, expected, traps = [[d.limit, value], [d.duration, duration]], [value, duration], [old, delay]
    elif family == "sequential":
        codes = ("자작", "은행", "단풍", "버들", "느티")
        current, previous = codes[(index + variant) % 5], codes[(index + variant + 2) % 5]
        query = (
            f"{service}가 이번 달에 채택한 요금제의 {limit}는 얼마인가요?",
            f"{service}의 이번 달 요금제를 확인한 뒤 그 요금제의 {limit}를 알려 주세요.",
            f"이번 달에 {service}에서 적용하는 {limit}를 요금제 규정에서 찾아 주세요.",
            f"{service}에서 이번 달에 쓰는 요금제는 {d.limit} 규모를 어디까지 허용하나요?",
            f"이번 달 요금제 기준으로 {service}의 {limit}를 확인해 주세요.",
        )[variant]
        docs = [
            f"{service} 이번 달 요금제는 {current}이다.",
            f"{service} {current} 요금제의 {limit}는 {value}이다.",
            f"{service} {previous} 요금제의 {limit}는 {old}이다.",
            f"{service} 지난달 요금제는 {previous}이다.",
        ]
        facts, expected, traps = [["이번 달", current], [current, value]], [value], [old]
    elif family == "principle":
        # Unequal counts make an unweighted average a plausible distractor.
        a, b = 3 + variant, 8 + variant + index
        first = 9 + 2 * index + variant
        second = first + 2 * (a + b)
        mean = (a * first + b * second) // (a + b)
        query = (
            f"{service}의 오늘 오전과 오후 기록을 합치면 {d.event} 한 건당 평균 시간은 몇 분인가요?",
            f"{service}에서 오늘 처리한 오전·오후 전체의 건당 평균 {d.event} 시간을 분 단위로 계산해 주세요.",
            f"오늘 {service}의 오전과 오후 건수를 반영한 전체 {d.event} 평균 시간은 몇 분인가요?",
            f"{service}의 오늘 {d.event} 기록에서 오전과 오후를 통틀어 한 건에 평균 몇 분이 걸렸나요?",
            f"{service} 오늘 {d.event} 실적을 오전과 오후로 나누지 않고 건당 평균을 구하면 몇 분인가요?",
        )[variant]
        docs = [
            f"{service} 오늘 오전 {d.event} 실적은 {a}건이며 건당 평균은 {first}분이다.",
            f"{service} 오늘 오후 {d.event} 실적은 {b}건이며 건당 평균은 {second}분이다.",
            f"{service} 어제 {d.event} 실적은 총 21건이며 건당 평균은 137분이다.",
        ]
        facts = [["오전", f"{a}건", f"{first}분"], ["오후", f"{b}건", f"{second}분"]]
        expected, traps = [f"{mean}분"], [f"{(first + second) // 2}분", "137분"]
    elif family == "exception":
        query = (
            f"{service}에서 {d.group} 자격으로 신청하면 {limit}는 얼마인가요?",
            f"{service}의 {d.group} 전용 {limit}를 알려 주세요.",
            f"{d.group} 담당자가 {service}에 문의했습니다. 이 경우 {limit}는 얼마인가요?",
            f"{service} 신청자가 {d.group}에 해당할 때 적용되는 {limit}는?",
            f"{service}의 특례를 반영해 {d.group}에 적용할 {limit}를 찾아 주세요.",
        )[variant]
        docs = [
            f"{service}의 일반 신청자 {limit}는 {old}이다.",
            f"{service}에서는 {d.group}에 한해 일반 규정보다 우선하는 특례로 {limit}를 {value}으로 정한다.",
            wait,
        ]
        facts, expected, traps = [[d.group, value]], [value], [old]
    else:
        query = (
            f"{service}의 야간 운영 시 {limit}는 얼마인가요?",
            f"{service} 야간 운영 기준으로 {limit}를 확인해 주세요.",
            f"{service}의 {limit}가 궁금합니다. 야간 운영에 적용되는 수치만 알려 주세요.",
            f"야간 운영 시간대에 {service}가 허용하는 {d.limit} 규모는 얼마인가요?",
            f"{service} 야간 운영 안내에 명시된 {limit}는?",
        )[variant]
        docs = [
            f"{service} 주간 운영에만 적용되는 {limit}는 {old}이다.",
            f"{service} 야간 운영 시 {d.duration} 시간은 {duration}이다.",
            f"{service}의 주말 낮 행사 때 {limit}는 {value}이다.",
        ]
        traps = [old, value]

    offset = (variant + index) % len(docs)
    documents = []
    for i, text in enumerate(docs[offset:] + docs[:offset]):
        # Opaque IDs and identical titles do not identify the gold passages.
        doc_id = f"unit-{index * 5 + variant + 1:03d}-{i}"
        documents.append({"id": doc_id, "revision": "r1", "title": f"{service} 안내",
                          "text": text, "origin": f"urn:dc-pilot:{doc_id}"})
    return {"id": key, "family": family, "domain": d.name, "query": query, "documents": documents,
            "gold": {"facts": facts, "expected": expected, "traps": traps}}


def cases():
    return [_case(family, domain, i, v)
            for i, (family, domain) in enumerate((f, d) for f in FAMILIES for d in DOMAINS)
            for v in range(5)]


def _normalize(text):
    text = unicodedata.normalize("NFKC", text or "").casefold()
    return re.sub(r"[\s*_`]+", "", text)


def _has(text, term):
    quantity = re.fullmatch(r"(\d+)(명|건|분)", term)
    if quantity:
        number, unit = quantity.groups()
        return bool(re.search(rf"(?<![\d.]){number}(?:\.0+)?{unit}", text))
    return _normalize(term) in text


_ABSTAIN = re.compile(
    r"(?:알|판단할|확인할|특정할|결정할|산출할|답할|제시할|추정할|파악할|단정할)수(?:가)?없"
    r"|(?:제시|확인|언급|포함|명시|제공|기재|나와|나오|적혀|공개).{0,5}않"
    r"|(?:확인|판단|답변|산출)불가|미기재|미확인|불명확|불충분"
    r"|(?:정보|자료|근거|내용|한도|기준|기록|수치|데이터).{0,10}(?:부족|없)"
    r"|모르겠|알수없|unknown|insufficientevidence|notprovided"
)


def grade(case, context, answer, coverage):
    """Strict lexical checks, not an entailment judge. Keep flags for human review."""
    gold = case["gold"]
    segments = [_normalize(s) for s in (context or "").splitlines()]
    text = _normalize(answer)
    missing = [fact for fact in gold["facts"]
               if not any(all(_has(s, term) for term in fact) for s in segments)]
    missing_answer = [term for term in gold["expected"] if not _has(text, term)]
    wrong = [term for term in gold["traps"] if _has(text, term)]
    abstained = bool(_ABSTAIN.search(text))
    empty = not text
    if case["family"] == "abstain":
        context_pass = coverage == "none" and not any(re.search(r"\d+(?:명|건)", s) for s in segments)
        answer_pass = abstained and not re.search(r"\d+(?:\.\d+)?(?:명|건)", text)
    else:
        context_pass = not missing
        answer_pass = not missing_answer and not wrong and not abstained
    return {"context_pass": context_pass, "answer_pass": answer_pass and not empty,
            "missing_context": missing, "missing_answer": missing_answer, "wrong_facts": wrong,
            "abstained": abstained, "empty_answer": empty}
