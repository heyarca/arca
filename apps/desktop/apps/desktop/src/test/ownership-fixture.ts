import type { MemoryIndex, MemoryPromise } from "../data/memory";
import { meetingHandoffFixture } from "./meeting-handoff-fixture";

export function ownershipFixture() {
  const { data, notes } = meetingHandoffFixture();
  const api = data.localMeetings!;
  notes.promises = notes.promises.slice(0, 2).map((p, i) => ({ ...p, who: "", receipt: "task-" + i, unclearWhose: true }));
  const detail = api.detail;
  const index: MemoryIndex = { ownerId: "self", decisions: [], entries: [
    { id: "someone", kind: "person", name: "Casey", lastAt: null, role: null, org: null },
  ], promises: notes.promises.map((p, i): MemoryPromise => ({
    id: p.receipt!, action: p.what, promisorId: i ? "self" : "unassigned", beneficiaryId: i ? "group" : "self",
    unclearWhose: true, status: "open", projectIds: [], dueAt: null, dueLocalDate: null, dueTimezone: null,
    source: { eventId: "event", channel: "recording", occurredAt: 0, threadId: null, meetingId: "sample-meeting",
      title: notes.title, quote: "", before: "", after: "" },
  })) };
  data.memoryIndex = async () => structuredClone(index);
  data.memorySearch = async () => ({ claims: [] });
  data.memoryEntity = async () => { throw Error("No page"); };
  api.detail = async id => ({ ...await detail(id), ownership: index.promises.filter(p => p.unclearWhose)
    .map(p => ({ id: "question-" + p.id, action: p.action, reason: "one microphone", promiseId: p.id, ...(p.id === "task-0" ? { segment: 0, quote: "I can compare the two plans by Friday." } : {}) })) });
  api.answerOwnership = async inputId => inputId === "sample-meeting";
  return { data, api, index, notes };
}
