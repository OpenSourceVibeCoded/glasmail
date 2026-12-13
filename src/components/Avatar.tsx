import { avatarHue, initials } from "../format";

export function Avatar({ name, address, size = 36 }: { name: string; address: string; size?: number }) {
  const hue = avatarHue(address || name);
  return (
    <div
      className="avatar"
      aria-hidden
      style={{
        width: size,
        height: size,
        fontSize: size * 0.38,
        background: `linear-gradient(145deg, hsl(${hue} 70% 62%), hsl(${hue + 18} 62% 48%))`,
      }}
    >
      {initials(name || address)}
    </div>
  );
}
