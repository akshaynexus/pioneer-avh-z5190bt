/* Public accessory metadata only. No phone or authentication traffic. */
#include "avh_dap_sys.h"

#ifdef AVH_MOCK_ACCESSORY
AVH_EXPORT int iapSetAccessoryInfo(const unsigned char *p) {
    errno = EIO;
    return p && p[0x127] == 0 ? 0 : 4;
}
#else
extern int iapSetAccessoryInfo(const unsigned char *info);
#define CHECK(x) do { if (!(x)) {printf("FAIL accessory line %d\n", __LINE__); return 1;} } while (0)
int main(void) {
    unsigned char info[0x128] = {0xe2, 1};
    const size_t src[] = {4, 0x8a, 0x4a, 0xca};
    const char *fields[] = {"Guest", "Lab", "Test", "VM"};
    for (size_t i = 0; i < 4; ++i) {
        memcpy(info + src[i], fields[i], strlen(fields[i]));
        info[src[i]+55] = 0x55; /* reject any copy of post-terminator bytes */
    }
    memcpy(info + 0x44, "\x08\x01\x01\x02\x03\x04", 6);
#ifdef AVH_STOCK_ID
    /* Compare the offsets against the real 8.11 public message formatter. */
    void *lib = dlopen("libiap_middleware_dio.so", RTLD_LAZY | RTLD_LOCAL);
    CHECK(lib);
    typedef int (*format_fn)(void *, void *, void *, void *, int);
    format_fn format = (format_fn)dlsym(lib, "iapSetiAP2IdentifyParameter");
    CHECK(format);
    unsigned char output[2048] = {0}, scratch[2048] = {0};
    for (int i = 0; i < 6; i++) CHECK(format(scratch, output, info, scratch, i) == 0);
    for (int i = 0; i < 4; i++) CHECK(!strcmp((char *)output + 4 + 68*i, fields[i]));
    CHECK(!strcmp((char *)output + 0x114, "8.1.1"));
    CHECK(!strcmp((char *)output + 0x124, "2.3.4"));
    printf("PASS stock identification fields\n");
#endif
    unsigned char original[sizeof(info)];
    memcpy(original, info, sizeof(info));
    CHECK(iapSetAccessoryInfo(info) == 0 && errno == EIO);
    CHECK(!memcmp(info, original, sizeof(info)));
    int fd = open("./identity", O_RDONLY);
    unsigned char record[267];
    CHECK(fd >= 0 && read(fd, record, sizeof(record)) == 266);
    close(fd);
    CHECK(!memcmp(record, "AVI1", 4) && !memcmp(record + 260, info + 0x44, 6));
    for (size_t i = 0; i < 4; ++i) {
        CHECK(!strcmp((char *)record + 4 + i*64, fields[i]));
        CHECK(record[4 + i*64 + 55] == 0);
    }
    unsigned char saved[267];
    fd = open("./saved", O_RDONLY);
    CHECK(fd >= 0 && read(fd, saved, sizeof saved) == 266 && !memcmp(saved, record, 266));
    close(fd);
    info[0x127] = 1;
    CHECK(iapSetAccessoryInfo(info) == 4 && errno == EIO && access("./identity", F_OK) != 0);
    info[0x127] = 0;
    info[1] = 0;
    CHECK(iapSetAccessoryInfo(info) == 0 && access("./identity", F_OK) != 0);
    info[1] = 1;
    info[0x44] = 10;
    CHECK(iapSetAccessoryInfo(info) == 0 && access("./identity", F_OK) != 0);
    info[0x44] = 8;
    fd = open("./skip", O_WRONLY | O_CREAT, 0600);
    CHECK(fd >= 0);
    close(fd);
    CHECK(iapSetAccessoryInfo(info) == 0 && access("./identity", F_OK) != 0);
    unlink("./skip");
    CHECK(access("./saved", F_OK) == 0); /* an earlier accepted record remains */
    printf("PASS wired identity fields, padding, rejection, bypass and forwarding\n");
    return 0;
}
#endif
