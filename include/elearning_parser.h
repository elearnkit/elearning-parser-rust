#ifndef ELEARNING_PARSER_H
#define ELEARNING_PARSER_H
#include <stdint.h>
#include <stddef.h>
#ifdef __cplusplus
extern "C" {
#endif
/* Borrow len readable ZIP bytes. Protocol 3 = summary, 4 = full.
 * Returns owned UTF-8 JSON (including parse errors), NULL on ABI failure. */
char *elk_parse_zip(const uint8_t *data, size_t len, uint32_t protocol);
/* Release each returned string once, without modifying it. NULL is OK. */
void elk_free(char *result);
#ifdef __cplusplus
}
#endif
#endif
