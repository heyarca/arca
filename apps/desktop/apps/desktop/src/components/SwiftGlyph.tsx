import record from "../assets/swift/MacRecordMic.svg?no-inline";

const artwork = { record };
export function SwiftGlyph({ name }: { name: keyof typeof artwork }) {
  return <img className="swift-glyph" src={artwork[name]} alt="" aria-hidden="true" draggable={false} />;
}
