import alert from "../assets/swift/alert.svg?no-inline";
import checklist from "../assets/swift/checklist.svg?no-inline";
import done from "../assets/swift/done.svg?no-inline";
import record from "../assets/swift/MacRecordMic.svg?no-inline";

const artwork = { record, alert, checklist, done };
export function SwiftGlyph({ name }: { name: keyof typeof artwork }) {
  return <img className="swift-glyph" src={artwork[name]} alt="" aria-hidden="true" draggable={false} />;
}
