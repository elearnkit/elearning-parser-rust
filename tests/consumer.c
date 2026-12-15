#include <stdio.h>
#include <stdlib.h>
#include "elearning_parser.h"

int main(int argc, char **argv) {
    if (argc != 2 || elk_parse_zip(NULL, 0, 4)) return 1;
    elk_free(NULL);
    FILE *file = fopen(argv[1], "rb");
    if (!file || fseek(file, 0, SEEK_END)) return 1;
    long size = ftell(file);
    if (size <= 0) return 1;
    rewind(file);
    uint8_t *data = malloc(size);
    if (!data || fread(data, 1, size, file) != (size_t)size) return 1;
    fclose(file);
    if (elk_parse_zip(data, size, 2)) return 1;
    for (unsigned p = 3; p <= 4; p++) {
        char *result = elk_parse_zip(data, size, p);
        if (!result) return 1;
        puts(result);
        elk_free(result);
    }
    free(data);
    return 0;
}
