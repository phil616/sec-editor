#include "test_support.h"

#include "document/secure_document.h"
#include "editor/line_index.h"
#include "security/secure_allocation.h"

#include <array>
#include <string_view>
#include <string>

void run_document_tests() {
    using namespace mempad;
    document::SecureDocument document;
    encoding::NewlineInfo newline{};
    CHECK(document.load(std::u16string_view{u"one\ntwo"}, encoding::TextEncoding::ascii, newline, L"input.txt"));
    CHECK(document.open() && document.secure() && !document.dirty());
    CHECK(document.insert(7, std::u16string_view{u"中"}));
    CHECK(document.encoding() == encoding::TextEncoding::utf8);
    CHECK(document.dirty());
    editor::LineIndex index;
    index.rebuild(document.text());
    CHECK(index.line_count() == 2);
    CHECK(index.line_for_position(5) == 1);
    CHECK(index.position(1, 1, document.text()) == 5);
    CHECK(document.erase(0, 4));
    index.rebuild(document.text());
    CHECK(index.line_count() == 1);
    document.close();
    CHECK(!document.open() && !document.text().secure());

    document::SecureDocument limited;
    std::u16string too_long(document::SecureDocument::max_line_units + 1U, u'x');
    CHECK(!limited.load(too_long, encoding::TextEncoding::ascii, newline, L"too-long.txt"));
    CHECK(!limited.open());

    // Rejected loads must preserve the current text and document metadata.
    constexpr std::u16string_view original = u"{\"标题\":\"原文\"}\n<div>保留内容</div>";
    CHECK(limited.load(original, encoding::TextEncoding::utf8_bom, newline, L"original.json"));
    CHECK(limited.insert(0, std::u16string_view{u"\t"}));
    std::u16string expected = u"\t";
    expected.append(original);
    const auto check_preserved = [&]() {
        std::u16string actual(limited.text().size(), u'\0');
        CHECK(limited.text().copy_to(actual));
        CHECK(actual == expected);
        CHECK(limited.open() && limited.dirty() && limited.secure());
        CHECK(limited.path() == L"original.json");
        CHECK(limited.encoding() == encoding::TextEncoding::utf8_bom);
        CHECK(limited.newline().selected == newline.selected);
    };
    CHECK(!limited.load(too_long, encoding::TextEncoding::ascii, {}, L"rejected.txt"));
    check_preserved();
    CHECK(!limited.replace(0, 1, too_long));
    check_preserved();

    // Exhaust secure crash-region slots without relying on OS memory pressure.
    // A new load cannot allocate its replacement; the old document must survive.
    std::array<security::SecureAllocation, 16> occupied;
    std::size_t count = 0;
    while (count < occupied.size() && occupied[count].allocate(1)) ++count;
    CHECK(count < occupied.size());
    CHECK(!limited.load(std::u16string_view{u"replacement"},
                        encoding::TextEncoding::ascii, {}, L"allocation-failed.txt"));
    check_preserved();
}
