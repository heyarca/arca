import petBody from "../assets/swift/PetBody.png";
import "../styles/pet.css";

// ArcaPet.swift: PetSprite.body eye boxes, eyeSpread -0.14, eyeScale 1.3.
const eyeBoxes = [{ x: .133, y: .566, width: .169, height: .106 }, { x: .482, y: .574, width: .212, height: .120 }] as const;
const eyeWidth = (eyeBoxes[0].width + eyeBoxes[1].width) / 2;
const eyeHeight = (eyeBoxes[0].height + eyeBoxes[1].height) / 2;
const pillWidth = eyeWidth * .58 * 1.3;

export function ArcaPet({ size = "hero", mood = "idle" }: {
  size?: "hero" | "avatar" | "nav" | "card" | "empty";
  mood?: "idle" | "listening" | "thinking";
}) {
  const height = pillWidth * (mood === "listening" ? 1.75 : mood === "thinking" ? 1.5 * .86 : 1.5);
  return (
    <span className={`arca-pet arca-pet--${size}`} data-mood={mood} aria-hidden="true">
      <span className="arca-pet-art">
        <img src={petBody} alt="" draggable={false} />
        <svg viewBox="0 0 1000 1000" focusable="false">
          {eyeBoxes.map((box, index) => {
            const centerX = box.x + box.width / 2 + (index === 0 ? -1 : 1) * eyeWidth * -.14;
            const centerY = box.y + box.height / 2 + eyeHeight * .18;
            return <rect key={index} className="arca-pet-eye" x={(centerX - pillWidth / 2) * 1000}
              y={(centerY - height / 2) * 1000} width={pillWidth * 1000} height={height * 1000}
              rx={pillWidth * 500} />;
          })}
        </svg>
      </span>
    </span>
  );
}
