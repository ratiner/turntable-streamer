// Generates the app icons from one piece of artwork.
//
//   npm run icons
//
// Writes public/favicon.svg plus the PNGs referenced by the web manifest and
// index.html. The outputs are committed, so this only needs to run when the
// artwork changes.
import { mkdirSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { Resvg } from '@resvg/resvg-js'

const pub = join(dirname(fileURLToPath(import.meta.url)), '..', 'public')

// Plinth background, shared by every variant.
const defs = `
  <defs>
    <linearGradient id="plinth" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#292524"/>
      <stop offset="1" stop-color="#171412"/>
    </linearGradient>
    <radialGradient id="vinyl" cx="0.45" cy="0.4" r="0.65">
      <stop offset="0" stop-color="#1c1917"/>
      <stop offset="1" stop-color="#0a0908"/>
    </radialGradient>
  </defs>`

// Top-down turntable on a 512×512 canvas: platter + record, tonearm resting on
// the outer grooves, pitch slider and a power light.
const C = { x: 226, y: 280 }
const grooves = [168, 152, 136, 120, 104, 88]
  .map((r) => `<circle cx="${C.x}" cy="${C.y}" r="${r}" fill="none" stroke="#2c2826" stroke-width="2.5"/>`)
  .join('')
const wedge = (a0, a1, r = 180) => {
  const p = (a) => [C.x + r * Math.cos((a * Math.PI) / 180), C.y + r * Math.sin((a * Math.PI) / 180)]
  const [x0, y0] = p(a0)
  const [x1, y1] = p(a1)
  return `<path d="M${C.x} ${C.y} L${x0.toFixed(1)} ${y0.toFixed(1)} A${r} ${r} 0 0 1 ${x1.toFixed(1)} ${y1.toFixed(1)} Z" fill="#fff" opacity="0.07"/>`
}
const artwork = `
  <circle cx="${C.x}" cy="${C.y}" r="194" fill="#57534e"/>
  <circle cx="${C.x}" cy="${C.y}" r="186" fill="#0c0a09"/>
  <circle cx="${C.x}" cy="${C.y}" r="182" fill="url(#vinyl)"/>
  ${grooves}
  ${wedge(-62, -28)}${wedge(118, 152)}
  <circle cx="${C.x}" cy="${C.y}" r="62" fill="#f59e0b"/>
  <circle cx="${C.x}" cy="${C.y}" r="46" fill="none" stroke="#b45309" stroke-width="3" opacity="0.6"/>
  <circle cx="${C.x}" cy="${C.y}" r="9" fill="#e7e5e4"/>

  <rect x="446" y="318" width="16" height="104" rx="8" fill="#0c0a09"/>
  <rect x="440" y="356" width="28" height="14" rx="4" fill="#a8a29e"/>
  <circle cx="454" cy="458" r="11" fill="#f59e0b"/>

  <line x1="420" y1="110" x2="450" y2="72" stroke="#a8a29e" stroke-width="12" stroke-linecap="round"/>
  <circle cx="452" cy="70" r="20" fill="#78716c"/>
  <circle cx="420" cy="110" r="38" fill="#44403c" stroke="#57534e" stroke-width="4"/>
  <circle cx="420" cy="110" r="18" fill="#a8a29e"/>
  <path d="M420 110 L430 300 L358 386" fill="none" stroke="#e7e5e4" stroke-width="12" stroke-linecap="round" stroke-linejoin="round"/>
  <g transform="translate(350 394) rotate(40)">
    <rect x="-18" y="-24" width="36" height="50" rx="7" fill="#f5f5f4"/>
    <rect x="-6" y="18" width="12" height="12" rx="3" fill="#f59e0b"/>
  </g>`

// `any` icon: rounded plinth with transparent corners.
const rounded = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512">${defs}
  <rect width="512" height="512" rx="112" fill="url(#plinth)"/>${artwork}
</svg>`

// Full-bleed variants: the platform applies its own mask, so keep the artwork
// inside the safe zone by scaling it around the centre.
const fullBleed = (scale) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512">${defs}
  <rect width="512" height="512" fill="url(#plinth)"/>
  <g transform="translate(256 256) scale(${scale}) translate(-256 -256)">${artwork}</g>
</svg>`

const png = (svg, size, file) => {
  const out = new Resvg(svg, { fitTo: { mode: 'width', value: size } }).render().asPng()
  const path = join(pub, file)
  mkdirSync(dirname(path), { recursive: true })
  writeFileSync(path, out)
  console.log(`${file} (${size}px, ${out.length} bytes)`)
}

writeFileSync(join(pub, 'favicon.svg'), rounded.replace(/\n\s*/g, ''))
console.log('favicon.svg')
png(rounded, 192, 'icons/icon-192.png')
png(rounded, 512, 'icons/icon-512.png')
png(fullBleed(0.72), 192, 'icons/icon-maskable-192.png')
png(fullBleed(0.72), 512, 'icons/icon-maskable-512.png')
png(fullBleed(0.86), 180, 'icons/apple-touch-icon.png')
png(rounded, 32, 'icons/favicon-32.png')
