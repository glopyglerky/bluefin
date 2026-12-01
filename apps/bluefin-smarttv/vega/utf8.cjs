'use strict';

// Some Hermes builds omit the standard encoder. The shared Sports model
// measures UTF-8 byte limits and must make the same decision on those builds.
function codeBytes(code) {
  if (code < 0x80) return [code];
  if (code < 0x800) return [0xc0 | (code >> 6), 0x80 | (code & 63)];
  if (code < 0x10000) return [0xe0 | (code >> 12), 0x80 | ((code >> 6) & 63), 0x80 | (code & 63)];
  return [0xf0 | (code >> 18), 0x80 | ((code >> 12) & 63), 0x80 | ((code >> 6) & 63), 0x80 | (code & 63)];
}

class UTF8Encoder {
  get encoding() { return 'utf-8'; }

  encode(value = '') {
    const input = String(value);
    const out = new Uint8Array(input.length * 3);
    const {written} = this.encodeInto(input, out);
    return out.slice(0, written);
  }

  encodeInto(value, destination) {
    if (!(destination instanceof Uint8Array)) throw new TypeError('Expected a Uint8Array.');
    let read = 0, written = 0;
    for (const char of String(value)) {
      const point = char.codePointAt(0);
      const data = codeBytes(point >= 0xd800 && point <= 0xdfff ? 0xfffd : point);
      if (written + data.length > destination.length) break;
      read += char.length;
      destination.set(data, written);
      written += data.length;
    }
    return {read, written};
  }
}

module.exports = UTF8Encoder;
