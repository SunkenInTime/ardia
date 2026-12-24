export const tilt = 0.577;

export function slab(reach: number, corner: number, depth: number) {
  const n = (value: number) => +value.toFixed(2);
  const center = reach - corner;
  const cut = corner * Math.SQRT1_2;
  const long = center + cut;
  const arc = `A${corner} ${n(corner * tilt)} 0 0 1`;
  const back = `A${corner} ${n(corner * tilt)} 0 0 0`;
  const at = (x: number, y: number, drop = 0) => `${n(x)} ${n(y * tilt + drop)}`;
  return {
    top: `M${at(long, -cut)} ${arc} ${at(long, cut)} L${at(cut, long)} ${arc} ${at(-cut, long)} L${at(-long, cut)} ${arc} ${at(-long, -cut)} L${at(-cut, -long)} ${arc} ${at(cut, -long)}Z`,
    side: `M${at(-reach, 0)} L${at(-reach, 0, depth)} ${back} ${at(-long, cut, depth)} L${at(-cut, long, depth)} ${back} ${at(cut, long, depth)} L${at(long, cut, depth)} ${back} ${at(reach, 0, depth)} L${at(reach, 0)} L${at(0, -center)}Z`,
    rim: `M${at(-reach, 0)} ${back} ${at(-long, cut)} L${at(-cut, long)} ${back} ${at(cut, long)} L${at(long, cut)} ${back} ${at(reach, 0)}`,
  };
}
