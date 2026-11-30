import library from "../assets/swift/TabLibrary.svg?no-inline";
import actions from "../assets/swift/TabTasks.svg?no-inline";
import profile from "../assets/swift/TabProfile.svg?no-inline";
import day from "../assets/swift/MacSidebarDay.svg?no-inline";
import memory from "../assets/swift/MacSidebarMemory.svg?no-inline";
import condition from "../assets/swift/MacSidebarCondition.svg?no-inline";
import record from "../assets/swift/MacRecordMic.svg?no-inline";
import compose from "../assets/swift/MacCompose.svg?no-inline";
import inspector from "../assets/swift/MacInspector.svg?no-inline";

const artwork = { library, actions, profile, day, memory, condition, record, compose, inspector };
export function SwiftGlyph({ name }: { name: keyof typeof artwork }) {
  return <img className="swift-glyph" src={artwork[name]} alt="" aria-hidden="true" draggable={false} />;
}
