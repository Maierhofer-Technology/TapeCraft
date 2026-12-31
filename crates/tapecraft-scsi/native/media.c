// Read-only macOS cartridge status. The only argument is a transient registry ID.
// Apple SDK: IOKit/scsi/SCSITaskLib.h. IBM LTO SCSI Reference GA32-0928-05,
// tables 55, 71, 74, 231, 258, 276, 306, 309, 311, 315, 326 and 416.
// SNIA LTFS 2.5.1 §10.4.2 defines the application name prefix.
#include <inttypes.h>
#include <stdbool.h>
#include <stdio.h>
#include <string.h>

enum State { UNAVAILABLE, BUSY, NOT_READY, NO_MEDIUM, CLEANING, READY };
enum Key {
    MODE, TYPE, DENSITY, FORMATTED, PARTITIONS, REMAINING, MAXIMUM,
    LOADS, WRITTEN, WP, WORM, LTFS, KEY_COUNT
};
typedef struct {
    enum State state;
    unsigned sense;
    bool known[KEY_COUNT];
    uint64_t value[KEY_COUNT];
} Report;

static void set(Report *r, enum Key k, uint64_t value) {
    r->known[k] = true;
    r->value[k] = value;
}

static uint64_t big(const uint8_t *b, size_t n) {
    uint64_t v = 0;
    while (n--) v = (v << 8) | *b++;
    return v;
}

static uint64_t registry_id(const char *arg) {
    if (strncmp(arg, "ioreg:0x", 8)) return 0;
    const char *digits = "0123456789abcdef";
    uint64_t id = 0;
    for (size_t i = 8; arg[i]; ++i) {
        const char *p = strchr(digits, arg[i]);
        if (!p || i >= 24) return 0;
        id = (id << 4) | (unsigned)(p - digits);
    }
    return id;
}

// Only current sense is applicable. Never interpret a deferred error as status.
static unsigned current_sense(const uint8_t *b, size_t n) {
    if (n >= 14 && (b[0] & 127) == 0x70 && b[7] >= 6)
        return ((b[2] & 15u) << 16) | (b[12] << 8) | b[13];
    if (n >= 8 && b[0] == 0x72)
        return ((b[1] & 15u) << 16) | (b[2] << 8) | b[3];
    return 0;
}

static Report failure(unsigned sense) {
    enum State s = NOT_READY;
    if (sense == 0x023a00) s = NO_MEDIUM;
    if (sense == 0x023003) s = CLEANING;
    return (Report){.state = s, .sense = sense};
}

static void mode(Report *r, const uint8_t *b, size_t n) {
    if (n != 4 || b[0] < 3 || !b[1]) return;
    set(r, MODE, b[1]);
    set(r, WP, b[2] >> 7);
    // LTO-5 to LTO-9 mode header data/WORM pairs. Do not extrapolate.
    unsigned generation = b[1] >> 4;
    unsigned kind = b[1] & 15;
    if (generation >= 5 && generation <= 9 && (kind == 8 || kind == 12))
        set(r, WORM, kind == 12);
}

// Current log pages only. Statistics from a previous mount are not evidence.
static void log_page(Report *r, uint8_t page, const uint8_t *b, size_t n) {
    if (n < 4 || (b[0] & 63) != page || b[1]) return;
    size_t end = 4 + big(b + 2, 2);
    if (end > n) return;
    bool valid = false, cleaner = false;
    unsigned wp = 255, worm = 255;
    int last = -1;
    for (size_t i = 4; i < end;) {
        if (end - i < 4) return;
        int id = (int)big(b + i, 2);
        size_t length = b[i + 3];
        i += 4;
        if (length > end - i || id <= last) return;
        last = id;
        if (page == 0x11 && id == 0x8001 && length >= 2)
            cleaner = (b[i] & 31) == 2;
        if (page == 0x17 && length == 1) {
            if (id == 0) valid = b[i] == 1;
            if (id == 0x80) wp = b[i];
            if (id == 0x81) worm = b[i];
        }
        i += length;
    }
    if (cleaner) r->state = CLEANING;
    if (!valid) return;
    // A positive protection indication always wins. A negative persistent
    // setting alone does not establish that the drive allows writing.
    if (wp == 1) set(r, WP, 1);
    if (worm == 1 || (worm == 0 && !r->known[WORM])) set(r, WORM, worm);
}

// MAM is optional. Only retain complete, correctly typed descriptors on
// partition zero. Never print labels, serials, application text or raw bytes.
static void attributes(Report *r, const uint8_t *b, size_t n) {
    if (n < 4) return;
    size_t available = big(b, 4);
    if (available < n - 4) n = available + 4;
    int last = -1;
    for (size_t i = 4; n - i >= 5;) {
        int id = (int)big(b + i, 2);
        unsigned format = b[i + 2] & 3;
        size_t length = big(b + i + 3, 2);
        i += 5;
        if (id <= last || length > n - i) return;
        last = id;
        const uint8_t *p = b + i;
        i += length;
        if (id == 0x0801 && format == 1 && length == 32)
            set(r, LTFS, !memcmp(p, "LTFS ", 5));
        if (format != 0) continue;
        if (length == 1) {
            if (id == 0x0006) set(r, FORMATTED, *p);
            if (id == 0x0405) set(r, DENSITY, *p);
            if (id == 0x0408) {
                set(r, TYPE, *p);
                if (*p == 1) r->state = CLEANING;
            }
        }
        if (length == 8) {
            uint64_t v = big(p, 8);
            if (v == UINT64_MAX) continue;
            if (id == 0x0000) set(r, REMAINING, v);
            if (id == 0x0001) set(r, MAXIMUM, v);
            if (id == 0x0003) set(r, LOADS, v);
            if (id == 0x0220) set(r, WRITTEN, v);
        }
    }
}

#ifndef TC_MEDIA_TEST
#include <CoreFoundation/CoreFoundation.h>
#include <IOKit/IOCFPlugIn.h>
#include <IOKit/IOKitLib.h>
#include <IOKit/scsi/SCSITaskLib.h>

typedef SCSITaskDeviceInterface **Device;
enum { CAP = 16384 };
enum Query { TUR, STATUS, HEADER, STATS, LIST, MAM };
// No data-out direction, generic CDB, movement or tape payload reads.
static const struct {
    uint8_t size;
    unsigned allocation;
    uint8_t command[16];
} queries[] = {
    [TUR]    = {6, 0, {0}},
    [STATUS] = {10, CAP, {0x4d, 0, 0x51, [7] = CAP >> 8}},
    [HEADER] = {6, 4, {0x1a, 8, 0x3f, 0, 4}},
    [STATS]  = {10, CAP, {0x4d, 0, 0x57, [7] = CAP >> 8}},
    [LIST]   = {16, 4, {0x8c, 3, [13] = 4}},
    [MAM]    = {16, CAP, {0x8c, [12] = CAP >> 8}},
};

static Report measure(Device dev) {
    Report r = {.state = READY};
    uint8_t b[CAP];
    bool retried = false;
    for (int q = TUR; q <= MAM; ++q) {
        SCSITaskInterface **t = (*dev)->CreateSCSITask(dev);
        if (!t) return (Report){.state = UNAVAILABLE};
        uint8_t cdb[16];
        memcpy(cdb, queries[q].command, sizeof cdb);
        unsigned limit = queries[q].allocation;
        memset(b, 0, sizeof b);
        SCSITaskSGElement sg = {.address = (uintptr_t)b, .length = limit};
        SCSITaskStatus status = kSCSITaskStatus_No_Status;
        SCSI_Sense_Data sense = {0};
        UInt64 received = 0;
        IOReturn rc = (*t)->SetCommandDescriptorBlock(t, cdb, queries[q].size);
        if (!rc) rc = (*t)->SetTimeoutDuration(t, 6000);
        if (!rc && limit)
            rc = (*t)->SetScatterGatherEntries(t, &sg, 1, limit,
                                               kSCSIDataTransfer_FromTargetToInitiator);
        if (!rc) rc = (*t)->ExecuteTaskSync(t, &sense, &status, &received);
        (*t)->Release(t);
        if (rc || received > limit) return (Report){.state = UNAVAILABLE};
        if (status == kSCSITaskStatus_BUSY || status == kSCSITaskStatus_TASK_SET_FULL ||
            status == kSCSITaskStatus_RESERVATION_CONFLICT)
            return (Report){.state = BUSY};
        if (status == kSCSITaskStatus_CHECK_CONDITION) {
            unsigned s = current_sense((const uint8_t *)&sense, sizeof sense);
            unsigned key = s >> 16;
            if (q == TUR && key == 6 && !retried) {
                retried = true;
                --q;
                continue;
            }
            if (q == TUR) {
                r = failure(s);
                if (r.state != NOT_READY || key != 2) return r;
                continue; // Only the device status page can refine a not-ready result.
            }
            if (r.state != READY) return r;
            if (key == 5 || (q >= LIST && (s == 0x030410 || s == 0x031112)))
                continue; // Unsupported optional page or inaccessible MAM.
            return failure(s); // Discard all previous data on a possible media change.
        }
        if (status != kSCSITaskStatus_GOOD) return (Report){.state = UNAVAILABLE};
        switch (q) {
        case TUR: break;
        case STATUS: log_page(&r, 0x11, b, received); break;
        case HEADER: mode(&r, b, received); break;
        case STATS: log_page(&r, 0x17, b, received); break;
        case LIST:
            if (received == 4 && big(b, 2) == 2 && !b[2] && b[3]) set(&r, PARTITIONS, b[3]);
            break;
        case MAM: attributes(&r, b, received); break;
        }
        if (r.state != READY) break;
    }
    return r;
}

static bool tape_unit(io_service_t unit) {
    if (!IOObjectConformsTo(unit, "IOSCSIMultipathedLogicalUnit")) return false;
    CFTypeRef type = IORegistryEntryCreateCFProperty(
        unit, CFSTR("Peripheral Device Type"), NULL, 0);
    int pdt = -1;
    bool tape = type && CFGetTypeID(type) == CFNumberGetTypeID()
        && CFNumberGetValue(type, kCFNumberIntType, &pdt) && pdt == 1;
    if (type) CFRelease(type);
    return tape;
}

static Report with_unit(uint64_t id, Report (*callback)(Device)) {
    Report r = {.state = UNAVAILABLE};
    if (!id) return r;
    CFMutableDictionaryRef match = IORegistryEntryIDMatching(id);
    if (!match) return r;
    io_service_t unit = IOServiceGetMatchingService(kIOMainPortDefault, match);
    if (!unit) return r;
    IOCFPlugInInterface **plugin = NULL;
    Device dev = NULL;
    SInt32 score = 0;
    IOReturn rc = kIOReturnUnsupported;
    if (tape_unit(unit))
        rc = IOCreatePlugInInterfaceForService(unit, kIOSCSITaskDeviceUserClientTypeID,
                                                kIOCFPlugInInterfaceID, &plugin, &score);
    IOObjectRelease(unit);
    if (rc == kIOReturnExclusiveAccess || rc == kIOReturnBusy) r.state = BUSY;
    if (!rc && plugin &&
        (*plugin)->QueryInterface(plugin, CFUUIDGetUUIDBytes(kIOSCSITaskDeviceInterfaceID),
                                  (LPVOID *)&dev) == S_OK && dev) {
        rc = (*dev)->IsExclusiveAccessAvailable(dev) ?
             (*dev)->ObtainExclusiveAccess(dev) : kIOReturnBusy;
        if (!rc) {
            r = callback(dev);
            if ((*dev)->ReleaseExclusiveAccess(dev)) r = (Report){.state = UNAVAILABLE};
        } else if (rc == kIOReturnExclusiveAccess || rc == kIOReturnBusy) r.state = BUSY;
    }
    if (dev) (*dev)->Release(dev);
    if (plugin) IODestroyPlugInInterface(plugin);
    return r;
}

int main(int argc, char **argv) {
    static const char *states[] = {"unavailable", "busy", "not_ready", "no_medium", "cleaning", "ready"};
    static const char *keys[] = {
        "mode_medium", "medium_type", "density", "formatted_density", "partitions",
        "remaining_mib", "maximum_mib", "loads", "written_mb", "write_protected", "worm", "ltfs_hint"
    };
    Report r = with_unit(argc == 2 ? registry_id(argv[1]) : 0, measure);
    printf("{\"state\":\"%s\"", states[r.state]);
    if (r.sense)
        printf(",\"sense\":\"%02x/%02x/%02x\"", r.sense >> 16, (r.sense >> 8) & 255, r.sense & 255);
    for (int i = 0; i < KEY_COUNT; ++i) {
        if (!r.known[i]) continue;
        printf(",\"%s\":", keys[i]);
        if (i >= WP) fputs(r.value[i] ? "true" : "false", stdout);
        else printf("%" PRIu64, r.value[i]);
    }
    puts("}");
    return 0;
}
#else
// Portable decoder checks. This build contains no IOKit device access.
#include <assert.h>
int main(void) {
    assert(registry_id("ioreg:0x1a") == 26);
    assert(!registry_id("ioreg:0x10000000000000000"));
    assert(!registry_id("ioreg:0x-1") && !registry_id("ioreg:0x1aX"));
    uint8_t missing[14] = {0x70, 0, 2, [7] = 6, [12] = 0x3a};
    assert(failure(current_sense(missing, sizeof missing)).state == NO_MEDIUM);
    assert(!current_sense(missing, 13));
    assert(failure(0x023a04).state == NOT_READY);
    uint8_t cleaning[8] = {0x72, 2, 0x30, 3};
    assert(failure(current_sense(cleaning, sizeof cleaning)).state == CLEANING);
    uint8_t vol[] = {23,0,0,15, 0,0,3,1,1, 0,128,3,1,1, 0,129,3,1,1};
    Report r = {.state = READY};
    mode(&r, (uint8_t[]){3,0x88,0,0}, 4);
    assert(r.known[WORM] && !r.value[WORM]);
    log_page(&r, 23, vol, sizeof vol - 1);
    assert(!r.value[WORM]);
    log_page(&r, 23, vol, sizeof vol);
    assert(r.value[WORM] && r.value[WP]);
    vol[8] = 0;
    r = (Report){.state = READY};
    log_page(&r, 23, vol, sizeof vol);
    assert(!r.known[WORM] && !r.known[WP]);
    mode(&r, (uint8_t[]){3,0x8c,0x80,0}, 4);
    assert(r.value[WORM] && r.value[WP]);
    uint8_t status[] = {17,0,0,6, 128,1,3,2,2,0};
    log_page(&r, 17, status, sizeof status);
    assert(r.state == CLEANING);
    uint8_t mam[54] = {0,0,0,50, 0,0,128,0,8, [16]=7, 8,1,1,0,32,'L','T','F','S',' '};
    for (size_t n = 0; n <= sizeof mam; ++n) {
        r = (Report){.state = READY};
        attributes(&r, mam, n);
        assert(r.known[REMAINING] == (n >= 17));
        assert(r.known[LTFS] == (n == sizeof mam));
    }
    assert(r.value[REMAINING] == 7 && r.value[LTFS]);
    return 0;
}
#endif
