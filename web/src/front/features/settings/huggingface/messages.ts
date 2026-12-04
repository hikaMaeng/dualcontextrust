// 연결 확인 결과(HfVerifyResult.error, 서버 server/huggingface/errors 의 코드) → 경고 문구 키(순수).
import { RSC } from "./resource";

export function verifyAlertKey(error: string | undefined): RSC {
  switch (error) {
    case "no-token":
      return RSC.SETTINGS_HUGGINGFACE_NOTOKEN_ALERT;
    case "invalid-token":
    case "auth-required":
    case "forbidden":
      return RSC.SETTINGS_HUGGINGFACE_INVALIDTOKEN_ALERT;
    case "rate-limited":
      return RSC.SETTINGS_HUGGINGFACE_RATELIMITED_ALERT;
    default:
      return RSC.SETTINGS_HUGGINGFACE_VERIFYFAILED_ALERT;
  }
}
