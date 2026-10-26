#include "test_support.h"

#include "document/secure_gap_buffer.h"
#include "security/secure_allocation.h"

#include <array>
#include <cstdint>
#include <string>
#include <string_view>
#include <vector>

namespace {
std::u16string snapshot(const mempad::document::SecureGapBuffer& buffer) {
    std::u16string result(buffer.size(), u'\0');
    CHECK(buffer.copy_to(result));
    return result;
}

std::u16string patterned_text(const std::size_t size) {
    constexpr std::u16string_view pattern = u"<div>中文\t日本語</div>\n{\"key\": [1, 2, 3]}\n";
    std::u16string result;
    while (result.size() < size) result.append(pattern);
    result.resize(size);
    return result;
}

void check_gap_moves() {
    using mempad::document::SecureGapBuffer;
    SecureGapBuffer buffer;
    CHECK(buffer.assign({}));
    const std::size_t capacity = buffer.capacity();
    // Move by less than, exactly, and more than the available gap. A full
    // buffer is important: erase/replace can move a zero-width gap.
    for (const std::size_t gap : {0U, 1U, 7U, 63U}) {
        const auto original = patterned_text(capacity - gap);
        for (const std::size_t distance : {1U, 7U, 8U, 63U, 64U, 1024U}) {
            for (const bool replace : {false, true}) {
                CHECK(buffer.assign(original));
                auto expected = original;
                const std::size_t position = expected.size() - distance;
                if (replace) {
                    CHECK(buffer.replace(position, position + 1U, std::u16string_view{u"改"}));
                    expected.replace(position, 1U, u"改");
                } else {
                    CHECK(buffer.erase(position, position + 1U));
                    expected.erase(position, 1U);
                }
                CHECK(snapshot(buffer) == expected);
                // The preceding edit leaves the gap at position (or position
                // + 1). Editing the end moves it in the other direction.
                CHECK(buffer.erase(expected.size() - 1U, expected.size()));
                expected.pop_back();
                CHECK(snapshot(buffer) == expected);
                CHECK(buffer.insert(0, std::u16string_view{u"始"}));
                expected.insert(0, u"始");
                CHECK(snapshot(buffer) == expected);
                CHECK(buffer.insert(buffer.size(), std::u16string_view{u"終"}));
                expected.append(u"終");
                CHECK(snapshot(buffer) == expected);
            }
        }
    }
}

void check_edit_sequences() {
    using mempad::document::SecureGapBuffer;
    constexpr std::array<std::u16string_view, 7> replacements{
        u"", u"x", u"中文", u"\U0001F600", u"\n\t", u"<p>内容</p>", u"{\"key\":1}"};
    // Fixed seeds make failures reproducible. Compare every edit, including
    // shrinking and growing edits at distant positions, with a string model.
    for (std::uint32_t seed : {1U, 0xC0FFEEU, 0x12345678U}) {
        auto random = [&seed]() {
            seed = seed * 1664525U + 1013904223U;
            return seed;
        };
        SecureGapBuffer buffer;
        auto expected = patterned_text(16000);
        CHECK(buffer.assign(expected));
        for (std::size_t edit = 0; edit < 2000U; ++edit) {
            std::size_t begin = random() % (expected.size() + 1U);
            if (begin != 0 && begin < expected.size() &&
                mempad::document::is_low_surrogate(expected[begin])) --begin;
            std::size_t end = begin + std::min<std::size_t>(random() % 17U, expected.size() - begin);
            if (end < expected.size() && mempad::document::is_low_surrogate(expected[end])) ++end;
            const auto text = replacements[random() % replacements.size()];
            switch (random() % 3U) {
            case 0:
                CHECK(buffer.insert(begin, text));
                expected.insert(begin, text);
                break;
            case 1:
                CHECK(buffer.erase(begin, end));
                expected.erase(begin, end - begin);
                break;
            default:
                CHECK(buffer.replace(begin, end, text));
                expected.replace(begin, end - begin, text);
                break;
            }
            CHECK(snapshot(buffer) == expected);
        }
    }
}

void check_growth_and_failures() {
    using mempad::document::SecureGapBuffer;
    SecureGapBuffer buffer;
    CHECK(buffer.assign({}));
    auto expected = patterned_text(buffer.capacity());
    CHECK(buffer.assign(expected));
    CHECK(buffer.insert(0, std::u16string_view{u"中\U0001F600"}));
    expected.insert(0, u"中\U0001F600");
    CHECK(snapshot(buffer) == expected);
    const auto growing = patterned_text(buffer.capacity());
    CHECK(buffer.replace(expected.size() - 2U, expected.size() - 1U, growing));
    expected.replace(expected.size() - 2U, 1U, growing);
    CHECK(snapshot(buffer) == expected);

    CHECK(!buffer.insert(buffer.size() + 1U, std::u16string_view{u"x"}));
    CHECK(!buffer.erase(3, 2));
    CHECK(!buffer.erase(0, buffer.size() + 1U));
    CHECK(!buffer.replace(3, 2, std::u16string_view{u"x"}));
    CHECK(snapshot(buffer) == expected);

    std::array<mempad::security::SecureAllocation, 16> occupied;
    std::size_t count = 0;
    while (count < occupied.size() && occupied[count].allocate(1)) ++count;
    CHECK(count < occupied.size());
    const auto too_large_for_capacity = patterned_text(buffer.capacity() + 1U);
    CHECK(!buffer.insert(0, too_large_for_capacity));
    CHECK(snapshot(buffer) == expected);
    CHECK(!buffer.replace(1, buffer.size() - 1U, too_large_for_capacity));
    CHECK(snapshot(buffer) == expected);
    CHECK(!buffer.assign(std::u16string_view{u"replacement"}));
    CHECK(snapshot(buffer) == expected);
}
}

void run_gap_buffer_tests() {
    using mempad::document::SecureGapBuffer;
    SecureGapBuffer buffer;
    CHECK(buffer.assign(std::u16string_view{u"alpha"}));
    CHECK(buffer.insert(5, std::u16string_view{u" beta"}));
    CHECK(snapshot(buffer) == u"alpha beta");
    CHECK(buffer.insert(0, std::u16string_view{u"["}));
    CHECK(buffer.insert(buffer.size(), std::u16string_view{u"]"}));
    CHECK(snapshot(buffer) == u"[alpha beta]");
    CHECK(buffer.erase(1, 6));
    CHECK(snapshot(buffer) == u"[ beta]");
    CHECK(buffer.replace(1, 2, std::u16string_view{u"value"}));
    CHECK(snapshot(buffer) == u"[valuebeta]");

    std::u16string large(12000, u'x');
    CHECK(buffer.assign(large));
    CHECK(buffer.capacity() >= large.size());
    CHECK(snapshot(buffer) == large);

    const std::array<char16_t, 3> scalar{0xD83D, 0xDE00, u'x'};
    CHECK(buffer.assign(scalar));
    CHECK(buffer.next_scalar(0) == 2);
    CHECK(buffer.previous_scalar(2) == 0);
    CHECK(buffer.next_scalar(2) == 3);
    CHECK(buffer.previous_scalar(3) == 2);
    CHECK(buffer.erase(buffer.previous_scalar(2), 2));
    CHECK(snapshot(buffer) == u"x");

    CHECK(buffer.assign(scalar));
    CHECK(buffer.erase(0, buffer.next_scalar(0)));
    CHECK(snapshot(buffer) == u"x");

    check_gap_moves();
    check_edit_sequences();
    check_growth_and_failures();
}
