// Draws the app icon (a 16x16 pixel-art shield, scaled to 512 px) into assets/icon.png. Run: node assets/make-icon.mjs
import { writeFileSync } from 'node:fs';
import { deflateSync } from 'node:zlib';

// A sentinel: knight helmet with glowing eyes (it watches your server) and an orange plume (CurseForge).
// . transparent, K outline, S steel, H highlight, D shadow, O/P plume, X visor, G eyes
const art = [
  "......OOOP......",
  ".....OOOOOP.....",
  "......OOOP......",
  "....KKKKKKKK....",
  "...KHHSSSSSSK...",
  "..KHHSSSSSSSDK..",
  "..KHSSSSSSSSDK..",
  "..KSSSSSSSSSDK..",
  "..KKKKKKKKKKKK..",
  "..KXGGXXXXGGXK..",
  "..KKKKKKKKKKKK..",
  "..KSSDSSDSSDDK..",
  "..KSSSSSSSSSDK..",
  "...KSSDSSDSDK...",
  "....KSSSSSDK....",
  ".....KKKKKK.....",
];
const colors = {
  ".": [0, 0, 0, 0], K: [30, 30, 31, 255], S: [167, 173, 179, 255], H: [227, 230, 232, 255], D: [107, 113, 119, 255],
  O: [241, 100, 54, 255], P: [194, 74, 34, 255], X: [17, 18, 19, 255], G: [108, 255, 74, 255],
};
const SIZE = 512, SCALE = SIZE / 16;
const raw = Buffer.alloc(SIZE * (SIZE * 4 + 1));
for (let y = 0; y < SIZE; y++) {
  raw[y * (SIZE * 4 + 1)] = 0; // filter: none
  for (let x = 0; x < SIZE; x++) {
    const c = colors[art[Math.floor(y / SCALE)][Math.floor(x / SCALE)]];
    raw.set(c, y * (SIZE * 4 + 1) + 1 + x * 4);
  }
}
const crcTable = Array.from({ length: 256 }, (_, n) => { for (let k = 0; k < 8; k++) n = n & 1 ? 0xedb88320 ^ (n >>> 1) : n >>> 1; return n >>> 0; });
const crc = (buf) => { let c = 0xffffffff; for (const b of buf) c = crcTable[(c ^ b) & 0xff] ^ (c >>> 8); return (c ^ 0xffffffff) >>> 0; };
const chunk = (type, data) => {
  const out = Buffer.alloc(12 + data.length);
  out.writeUInt32BE(data.length, 0); out.write(type, 4, 'ascii'); data.copy(out, 8);
  out.writeUInt32BE(crc(out.subarray(4, 8 + data.length)), 8 + data.length);
  return out;
};
const ihdr = Buffer.alloc(13);
ihdr.writeUInt32BE(SIZE, 0); ihdr.writeUInt32BE(SIZE, 4); ihdr[8] = 8; ihdr[9] = 6; // 8-bit RGBA
writeFileSync(new URL('./icon.png', import.meta.url), Buffer.concat([
  Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', ihdr), chunk('IDAT', deflateSync(raw)), chunk('IEND', Buffer.alloc(0)),
]));
