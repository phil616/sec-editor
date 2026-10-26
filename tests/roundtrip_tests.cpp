#include "test_support.h"

#include "encoding/encoding.h"
#include "document/secure_document.h"

#include <cstddef>
#include <string>
#include <vector>

namespace {
void roundtrip(const std::u16string& text, const mempad::encoding::TextEncoding encoding,
               const mempad::encoding::NewlineKind newline) {
    using namespace mempad::encoding;
    std::size_t bytes = 0;
    CHECK(encoded_size(text, encoding, newline, bytes));
    std::vector<std::byte> output(bytes);
    std::size_t written = 0;
    CHECK(encode(text, encoding, newline, output, written));
    CHECK(written == bytes);
    const Analysis info = analyze(output);
    CHECK(info.ok);
    CHECK(info.utf16_units == text.size());
    std::u16string decoded(info.utf16_units, u'\0');
    CHECK(decode(output, info, decoded));
    CHECK(decoded == text);
}
}

void run_roundtrip_tests() {
    using namespace mempad::encoding;
    const std::u16string sample = u"ASCII 中文 日本語 \U0001F600\nsecond";
    roundtrip(sample, TextEncoding::utf8, NewlineKind::lf);
    roundtrip(sample, TextEncoding::utf8_bom, NewlineKind::crlf);
    roundtrip(sample, TextEncoding::utf16_le, NewlineKind::cr);
    roundtrip(sample, TextEncoding::utf16_be, NewlineKind::crlf);
    roundtrip(u"", TextEncoding::utf8_bom, NewlineKind::crlf);

    // Encode actual edited gap-buffer contents. Checking only string input to
    // the encoder misses corruption introduced before the save path copies it.
    std::u16string expected;
    for (std::size_t row = 0; row < 600U; ++row) {
        expected.append(u"\t<div>中文\U0001F600</div>\n{\"key\": [1, 2, 3]}\n");
    }
    mempad::document::SecureDocument document;
    CHECK(document.load(expected, TextEncoding::utf8, {}, L"regression.json"));
    CHECK(document.insert(0, std::u16string_view{u"始"}));
    expected.insert(0, u"始");
    CHECK(document.replace(document.text().size() - 2U, document.text().size() - 1U,
                           std::u16string_view{u"終"}));
    expected.replace(expected.size() - 2U, 1U, u"終");
    CHECK(document.erase(1, 2));
    expected.erase(1, 1);
    std::u16string actual(document.text().size(), u'\0');
    CHECK(document.text().copy_to(actual));
    CHECK(actual == expected);
    for (const auto encoding : {TextEncoding::utf8, TextEncoding::utf8_bom,
                                TextEncoding::utf16_le, TextEncoding::utf16_be}) {
        for (const auto newline : {NewlineKind::lf, NewlineKind::crlf, NewlineKind::cr}) {
            roundtrip(actual, encoding, newline);
        }
    }

    std::vector<std::byte> near_limit(8U * 1024U * 1024U - 1U, std::byte{'a'});
    const Analysis result = analyze(near_limit);
    CHECK(result.ok);
    CHECK(result.utf16_units == near_limit.size());
}
