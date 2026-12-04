import type { DatasetEmbedding } from "dualcontext_domain/common";
import { maxIndexedDimensions } from "dualcontext_domain/common";

// 임베딩 카드의 순수 함수: MRL 선택지 · 모델 바꿈.

/** 흔한 Matryoshka 절단 차원. 측정한 원본보다 작은 것만 선택지가 된다. */
const commonMrl = [64, 128, 256, 384, 512, 768, 1024, 1536, 2000];

/**
 * MRL 선택지(오름차순). 원본 차원을 모르면 빈 배열. 원본 미만이면서 HNSW 한도(2,000) 이하만 고른다.
 * 저장된 값이 표준 목록에 없으면 그 값도 넣는다(옛 설정을 화면이 지우지 않게).
 */
export function mrlChoices(dimensions: number | null, current: number | null): number[] {
  if (dimensions === null) return current === null ? [] : [current];
  const limit = Math.min(dimensions, maxIndexedDimensions);
  const choices = commonMrl.filter((value) => value < dimensions && value <= limit);
  if (current !== null && !choices.includes(current)) choices.push(current);
  return choices.sort((a, b) => a - b);
}

/** 원본이 HNSW 한도를 넘어 MRL 이 꼭 필요한가. */
export function mrlRequired(dimensions: number | null): boolean {
  return dimensions !== null && dimensions > maxIndexedDimensions;
}

/** 모델을 바꾸면 측정한 차원과 MRL 이 더는 맞지 않으므로 비운다(다시 잰다). 같은 모델이면 그대로. */
export function withModel(embedding: DatasetEmbedding, model: string): DatasetEmbedding {
  if (embedding.model === model) return embedding;
  return { ...embedding, model, dimensions: null, mrlDimensions: null };
}

/** 숫자 입력란의 글을 양의 정수로 읽는다. 비었거나 잘못되면 null. */
export function positiveIntOrNull(text: string): number | null {
  const value = Number(text);
  return text.trim() !== "" && Number.isInteger(value) && value > 0 ? value : null;
}
