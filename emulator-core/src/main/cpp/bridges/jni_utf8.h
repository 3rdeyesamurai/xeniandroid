#pragma once

// Java strings are UTF-16 and GetStringUTFChars/NewStringUTF use Modified UTF-8
// (supplementary characters as surrogate pairs of 3 bytes each, NUL as C0 80).
// The Rust runtime requires standard UTF-8, so these helpers convert through
// UTF-16 directly.

#include <jni.h>

#include <cstdint>
#include <string>
#include <string_view>

namespace fold7_jni {

inline void AppendUtf8(std::string& out, uint32_t cp) {
  if (cp < 0x80) {
    out.push_back(static_cast<char>(cp));
  } else if (cp < 0x800) {
    out.push_back(static_cast<char>(0xC0 | (cp >> 6)));
    out.push_back(static_cast<char>(0x80 | (cp & 0x3F)));
  } else if (cp < 0x10000) {
    out.push_back(static_cast<char>(0xE0 | (cp >> 12)));
    out.push_back(static_cast<char>(0x80 | ((cp >> 6) & 0x3F)));
    out.push_back(static_cast<char>(0x80 | (cp & 0x3F)));
  } else {
    out.push_back(static_cast<char>(0xF0 | (cp >> 18)));
    out.push_back(static_cast<char>(0x80 | ((cp >> 12) & 0x3F)));
    out.push_back(static_cast<char>(0x80 | ((cp >> 6) & 0x3F)));
    out.push_back(static_cast<char>(0x80 | (cp & 0x3F)));
  }
}

// Standard UTF-8 of a Java string; an unpaired surrogate becomes U+FFFD.
inline std::string JStringToUtf8(JNIEnv* env, jstring s) {
  if (!s) return {};
  const jsize len = env->GetStringLength(s);
  std::u16string units(static_cast<size_t>(len), u'\0');
  if (len > 0) {
    env->GetStringRegion(s, 0, len, reinterpret_cast<jchar*>(units.data()));
    if (env->ExceptionCheck()) {
      env->ExceptionClear();
      return {};
    }
  }
  std::string out;
  out.reserve(units.size());
  for (size_t i = 0; i < units.size(); ++i) {
    const uint32_t u = units[i];
    if (u >= 0xD800 && u <= 0xDBFF && i + 1 < units.size() &&
        units[i + 1] >= 0xDC00 && units[i + 1] <= 0xDFFF) {
      AppendUtf8(out, 0x10000 + ((u - 0xD800) << 10) + (units[i + 1] - 0xDC00));
      ++i;
    } else if (u >= 0xD800 && u <= 0xDFFF) {
      AppendUtf8(out, 0xFFFD);
    } else {
      AppendUtf8(out, u);
    }
  }
  return out;
}

// Java string from standard UTF-8; an invalid or truncated sequence becomes
// U+FFFD.
inline jstring Utf8ToJString(JNIEnv* env, std::string_view in) {
  std::u16string units;
  units.reserve(in.size());
  size_t i = 0;
  while (i < in.size()) {
    const uint8_t b = static_cast<uint8_t>(in[i]);
    uint32_t cp = 0xFFFD;
    size_t need = 0;
    uint32_t min = 0;
    if (b < 0x80) {
      cp = b;
    } else if (b >= 0xC2 && b <= 0xDF) {
      need = 1;
      cp = b & 0x1F;
      min = 0x80;
    } else if (b >= 0xE0 && b <= 0xEF) {
      need = 2;
      cp = b & 0x0F;
      min = 0x800;
    } else if (b >= 0xF0 && b <= 0xF4) {
      need = 3;
      cp = b & 0x07;
      min = 0x10000;
    }
    ++i;
    for (size_t k = 0; k < need; ++k) {
      if (i >= in.size() || (static_cast<uint8_t>(in[i]) & 0xC0) != 0x80) {
        cp = 0xFFFD;
        break;
      }
      cp = (cp << 6) | (static_cast<uint8_t>(in[i]) & 0x3F);
      ++i;
    }
    if (need && (cp < min || cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF))) {
      cp = 0xFFFD;
    }
    if (cp >= 0x10000) {
      cp -= 0x10000;
      units.push_back(static_cast<char16_t>(0xD800 + (cp >> 10)));
      units.push_back(static_cast<char16_t>(0xDC00 + (cp & 0x3FF)));
    } else {
      units.push_back(static_cast<char16_t>(cp));
    }
  }
  return env->NewString(reinterpret_cast<const jchar*>(units.data()),
                        static_cast<jsize>(units.size()));
}

}  // namespace fold7_jni
