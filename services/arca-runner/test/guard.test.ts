import { test } from "node:test";
import assert from "node:assert/strict";
import { isOutward } from "../src/guard.ts";

test("outward actions are detected", () => {
  for (const t of ["체리 대표님께 슬랙 보내줘", "메일 발송해", "카톡 전송해줘", "30만원 송금해", "결제 진행해", "인스타에 게시해", "운영에 배포해줘", "send the deck to Juno", "publish the post", "pay the invoice", "답장 써서 보내", "오래된 브랜치 삭제해", "그 파일 지워줘", "delete the old tag"])
    assert.equal(isOutward(t), true, t);
});

test("inward work and questions are not", () => {
  for (const t of ["research 폴더 정리해줘", "반지 어디까지 했지?", "README에 한 줄 추가해", "postgres 마이그레이션 확인", "점심 뭐 먹지"])
    assert.equal(isOutward(t), false, t);
});
