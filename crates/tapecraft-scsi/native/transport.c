// Narrow macOS transport. IBM GA32-0928-05 sections 4.12, 5.2, 6.5-6.8.
// This process owns one existing logical unit. Only the two fixed sequential
// layouts below are exposed. No operator-supplied opcodes, seeks or raw dumps.
#define main media_main
#include "media.c"
#undef main
#include <stdlib.h>
#include <signal.h>
#include <arpa/inet.h>

// The standalone device-free CI test is compiled without Cargo's build script.
#if defined(TC_TRANSPORT_TEST) && !defined(TC_APP_VERSION)
#define TC_APP_VERSION "test"
#endif

enum { BLOCK = 524288, MARK = -2, END_DATA = -3, MAX_INDEX = 64 * 1024 * 1024 };
static uint8_t record[BLOCK];
static bool writing, compression, check_only;
static bool changed, original_dce, media_changed;
static bool fail(const char *msg) {
    fprintf(stderr, "%s\n", msg);
    return false;
}

#ifdef TC_TRANSPORT_TEST
// The unit test replaces only the I/O boundary. No real task can be issued.
static int task(Device, uint8_t[16], unsigned, uint8_t *, unsigned, bool, unsigned);
#else
static int task(Device d, uint8_t cdb[16], unsigned clen, uint8_t *bytes,
                unsigned size, bool out, unsigned seconds) {
    SCSITaskInterface **t = (*d)->CreateSCSITask(d);
    if (!t) return -1;
    SCSITaskSGElement sg = {.address = (uintptr_t)bytes, .length = size};
    SCSITaskStatus status = kSCSITaskStatus_No_Status;
    SCSI_Sense_Data sd = {0};
    UInt64 done = 0;
    IOReturn rc = (*t)->SetCommandDescriptorBlock(t, cdb, clen);
    if (!rc) rc = (*t)->SetTimeoutDuration(t, seconds * 1000);
    if (!rc && size)
        rc = (*t)->SetScatterGatherEntries(t, &sg, 1, size, out ?
            kSCSIDataTransfer_FromInitiatorToTarget : kSCSIDataTransfer_FromTargetToInitiator);
    if (!rc) rc = (*t)->ExecuteTaskSync(t, &sd, &status, &done);
    (*t)->Release(t);
    if (!rc && status == kSCSITaskStatus_GOOD && done <= size &&
        ((!out && cdb[0]!=8) || done == size))
        return (int)done;
    const uint8_t *s = (const uint8_t *)&sd;
    const unsigned sense = current_sense(s, sizeof sd);
    if ((sense >> 16) == 6) media_changed = true;
    // IBM 1/3700 is a rounded parameter. Permit it only on the proposed
    // partition mode page. Validate the returned sizes before FORMAT MEDIUM.
    if (!rc && status==kSCSITaskStatus_CHECK_CONDITION && sense==0x013700 &&
        cdb[0]==0x15 && out && size==20 && done==20 && bytes[4]==0x11)
        return (int)done;
    if (!rc && status == kSCSITaskStatus_CHECK_CONDITION && cdb[0] == 8 &&
        (s[0] & 127) == 0x70 && s[7] >= 6) {
        if (s[2] == 8 && sense == 0x080005 && done == 0) return END_DATA;
        if (s[2] == 0x80 && sense == 1 && done == 0 &&
            s[0] == 0xf0 && big(s+3,4) == size) return MARK;
        // Variable record underlength. Only accept matching positive residuals.
        if (s[2] == 0x20 && s[0] == 0xf0 && sense == 0 && done && done < size &&
            big(s + 3, 4) == size - done) return (int)done;
    }
    fprintf(stderr, "SCSI %02x failed (transport %08x, status %02x, sense %06x, length %llu/%u).\n",
            cdb[0], (unsigned)rc, (unsigned)status, sense, (unsigned long long)done, size);
    return -1;
}
#endif

static bool position(Device d, unsigned partition, uint64_t object) {
    uint8_t cmd[16] = {0x34, 6}, p[32] = {0};
    return task(d, cmd, 10, p, sizeof p, false, 120) == 32 &&
        (p[0] & 0xcd) == (object == 0 ? 0x80 : 0) &&
        big(p + 4, 4) == partition && big(p + 8, 8) == object &&
        (object != 0 || big(p + 16, 8) == 0);
}

static bool locate_start(Device d, unsigned partition) {
    uint8_t cmd[16] = {0x92, 2, 0, (uint8_t)partition};
    return task(d, cmd, 16, NULL, 0, false, 2940) == 0 && position(d, partition, 0);
}

static bool mode_page(Device d, uint8_t page, uint8_t b[64]) {
    uint8_t cmd[16] = {0x1a, 0, page, 0, 64};
    int n = task(d, cmd, 6, b, 64, false, 60);
    return n == 28 && b[0] == 27 && b[1] == 0x88 && b[3] == 8 &&
           b[4] == 0x5e && !big(b + 9, 3) && b[12] == page && b[13] == 14;
}

static bool select_page(Device d, const uint8_t current[64]) {
    uint8_t cmd[16] = {0x15, 0x10, 0, 0, 20};
    // PF=1, SP=0. Keep the existing buffered mode, no block descriptor.
    uint8_t body[20] = {0, 0, (uint8_t)(current[2] & 0x7f), 0};
    memcpy(body + 4, current + 12, 16);
    return task(d, cmd, 6, body, sizeof body, true, 120) == sizeof body;
}

static bool compression_matches(Device d, bool enabled) {
    uint8_t b[64];
    return mode_page(d, 0x0f, b) && (b[14] >> 7) == enabled;
}

static bool set_compression(Device d, bool enabled) {
    uint8_t b[64];
    if (!mode_page(d, 0x0f, b) || !(b[14] & 0x40)) return false;
    if ((b[14] >> 7) == enabled) return true;
    b[14] = (uint8_t)((b[14] & 127) | (enabled ? 128 : 0));
    return select_page(d, b) && compression_matches(d, enabled);
}

static bool encryption_off(Device d) {
    // SECURITY PROTOCOL IN only. Never change encryption policy or keys.
    uint8_t cmd[16] = {0xa2,0x20,0,0x20,0,0,0,0,2,0}, status[512] = {0};
    int n = task(d, cmd, 12, status, sizeof status, false, 60);
    return n >= 24 && big(status,2) == 0x20 && big(status+2,2) + 4 == (unsigned)n &&
           status[5] == 0;
}

static bool plain_blocks(Device d) {
    // Control Data Protection subpage. Do not silently drop mandatory CRCs.
    uint8_t cmd[16]={0x1a,8,0x0a,0xf0,64}, b[64];
    int n = task(d,cmd,6,b,sizeof b,false,60);
    return n==36 && !b[3] && b[4]==0x4a && b[5]==0xf0 &&
        big(b+6,2)==28 && !b[8] && !(b[10]&0xc0);
}

static bool unlocked(Device d) {
    // A missing vendor-specific attribute is allowed, an active lock is not.
    uint8_t cmd[16] = {0x8c, [12] = CAP >> 8}, data[CAP];
    int n = task(d, cmd, 16, data, CAP, false, 60);
    if (n <= 4 || big(data,4) != (unsigned)n - 4) return false;
    for (int i = 4; i < n;) {
        if (n-i < 5) return false;
        int key = (int)big(data+i,2), len = (int)big(data+i+3,2);
        i += 5;
        if (len > n-i) return false;
        if (key == 0x1623 && (len != 1 || data[i])) return false;
        i += len;
    }
    return true;
}

static int read_record(Device d) {
    uint8_t cmd[16] = {8, 0, BLOCK >> 16, 0, 0};
    return task(d, cmd, 6, record, BLOCK, false, 1200);
}

// Fail early on ambiguous media. This filter alone never proves blankness.
static bool candidate(const Report *r) {
    return r->state==READY && r->known[WP] && !r->value[WP] &&
        r->known[WORM] && !r->value[WORM] && r->known[TYPE] && !r->value[TYPE] &&
        r->known[DENSITY] && r->value[DENSITY]==0x5e && r->known[PARTITIONS] &&
        r->value[PARTITIONS]==1 && r->known[MAXIMUM] && r->known[REMAINING] &&
        r->value[MAXIMUM]>=11000000 && r->value[MAXIMUM]==r->value[REMAINING] && !r->value[LTFS];
}

static bool check_blank(Device d, Report *r) {
    uint8_t page[64];
    if (!candidate(r) || !unlocked(d))
        return fail("Requires a blank, unlocked, full-capacity LTO-8 RW cartridge.");
    if (!mode_page(d, 0x11, page) || (page[2] & 128) || page[14] != 3 ||
        page[15] != 0 || page[16] != 0x3c || page[17] != 3)
        return fail("Unexpected partition mode or fixed block size.");
    if (!mode_page(d, 0x0f, page) || !(page[14] & 64))
        return fail("Compression settings unavailable.");
    original_dce = (page[14] & 128) != 0;
    if (!encryption_off(d)) return fail("Could not establish that drive encryption is off.");
    if (!plain_blocks(d)) return fail("Unknown or protected block mode.");
    if (!position(d,0,0) || read_record(d) != END_DATA || !position(d,0,0))
        return fail("Blank check failed. Expected end of data at object zero.");
    return true;
}

static bool partition_sizes(const uint8_t page[64]) {
    uint64_t a=big(page+20,2), b=big(page+22,2);
    return page[18]==0x19 && a>=100 && a<=240 && b>10000 && b<12000 &&
           a+b<=12000 && big(page+24,4)==0;
}

static bool format_two(Device d) {
    // MP 11h IDP, wrap-wise, 10^9-byte units. The drive rounds up to its
    // minimum allocation or down to the next smaller legal boundary.
    uint8_t page[64], format[16] = {4, 0, 1};
    if (!mode_page(d, 0x11, page) || !position(d,0,0) || (page[2] & 128) || page[15] != 0)
        return fail("Partition state changed.");
    const uint8_t layout[16] = {0x11,14,3,1,0x3c,3,0x19,0,0,116,255,255,0,0,0,0};
    memcpy(page + 12, layout, sizeof layout);
    if (!select_page(d, page) || !mode_page(d,0x11,page) ||
        page[15] > 1 || !partition_sizes(page) || !position(d,0,0))
        return fail("Could not verify the proposed partition layout.");
    if ((page[2]&128) || media_changed || !unlocked(d) || !encryption_off(d))
        return fail("Protection settings changed before formatting.");
    if (task(d,format,6,NULL,0,false,3240) != 0) return fail("Format did not complete.");
    if (!position(d,0,0) || !mode_page(d,0x11,page) || page[15] != 1 ||
        !partition_sizes(page))
        return fail("Unexpected partition layout after format.");
    return true;
}

static bool write_record(Device d, unsigned n) {
    uint8_t cmd[16] = {0x0a, 0, (uint8_t)(n>>16), (uint8_t)(n>>8), (uint8_t)n};
    if (!n) { cmd[0] = 0x10; cmd[4] = 1; } // one synchronous filemark
    return task(d,cmd,6,record,n,true,1200) == (int)n;
}

static bool mam_metadata(Device d) {
    // SNIA LTFS 2.5.1 section 10.4. Only for a newly created volume, P0.
    _Static_assert(sizeof(TC_APP_VERSION) - 1 <= 8, "Application version exceeds MAM field");
    uint8_t fields[94] = {0};
    unsigned at = 4;
    static const struct { unsigned key, len; const char *text; } list[] = {
        {0x800,8,"Maierhof"}, {0x801,32,"LTFS TapeCraft"}, {0x802,8,TC_APP_VERSION},
        {0x80b,16,"2.5.0"}, {0x1623,1,NULL}
    };
    if (!unlocked(d)) return fail("Volume lock changed.");
    for (unsigned i=0; i<5; ++i) {
        const unsigned k=list[i].key, len=list[i].len;
        const char *v=list[i].text;
        if (at+5+len>sizeof fields || (v && strlen(v)>len)) return false;
        fields[at++] = (uint8_t)(k>>8);
        fields[at++] = (uint8_t)k;
        fields[at++] = v ? 1 : 0;
        fields[at++] = 0;
        fields[at++] = (uint8_t)len;
        if (v) { memset(fields + at, ' ', len); memcpy(fields + at, v, strlen(v)); }
        at += len;
    }
    fields[3] = (uint8_t)(at-4);
    uint8_t cmd[16] = {0x8d,1,[13]=(uint8_t)at};
    if (task(d,cmd,16,fields,at,true,120) != (int)at) return fail("MAM write failed.");
    uint8_t check[16]={0x8c,[8]=8,[12]=CAP>>8}, data[CAP];
    int n = task(d,check,16,data,CAP,false,60);
    if (n<4 || big(data,4) != (unsigned)n-4) return fail("Cannot verify MAM.");
    unsigned expect=4;
    for (int i=4; i<n && expect<at;) {
        if (n-i<5) return false;
        int len=(int)big(data+i+3,2);
        if (len>n-i-5) return false;
        if (big(data+i,2)==big(fields+expect,2)) {
            if (len!=fields[expect+4] || memcmp(data+i+5,fields+expect+5,len))
                return fail("MAM metadata differs.");
            expect+=5+len;
        }
        i+=5+len;
    }
    return expect==at;
}

// Stream framing. The client cannot request a rewind, an arbitrary position,
// a firmware operation or a change to any existing LTFS volume.
static bool reply(unsigned n) {
    uint32_t length=htonl(n);
    return fwrite(&length,4,1,stdout)==1 && (!n || fwrite(record,1,n,stdout)==n) &&
           !fflush(stdout);
}

static bool exchange(Device d) {
    unsigned p=writing ? 1 : 0, completed=0;
    uint8_t vol1[80]={0};
    uint64_t object=0, payload=0, index_size=0;
    bool index=false;
    for (;;) {
        uint8_t request[5];
        if (fread(request,1,5,stdin)!=5) return fail("Session interrupted.");
        unsigned n=(unsigned)big(request+1,4);
        if (request[0]=='F' && !n) {
            if (completed==2) return !writing || mam_metadata(d);
            return !writing && completed==1 && object==4;
        }
        if (completed==2 || n>BLOCK || request[0]!=(writing?'W':'R') || (!writing && n))
            return fail("Invalid record request.");
        if (writing && n && fread(record,1,n,stdin)!=n) return false;
        if (!object) {
            if (writing) {
                if (n!=80 || memcmp(record,"VOL1",4) || record[10]!='L' ||
                    !memcmp(record+4,"CLN",3) || memcmp(record+24,"LTFS",4) ||
                    record[79]!='4') return fail("Invalid VOL1.");
                for (unsigned i=4; i<10; ++i)
                    if (!(record[i]>='A' && record[i]<='Z') &&
                        !(record[i]>='0' && record[i]<='9')) return fail("Invalid volume serial.");
                if (!completed) memcpy(vol1,record,n);
                else if (memcmp(record,vol1,n)) return fail("Partition labels differ.");
            }
            if (writing && !completed) {
                changed = true;
                if (!set_compression(d,compression) || !encryption_off(d))
                    return fail("Cannot verify requested drive settings before format.");
                if (!format_two(d)) return false;
                if (!set_compression(d,compression) || !encryption_off(d))
                    return fail("Cannot verify compression or encryption after format.");
            }
            if (!locate_start(d,p)) return fail("Could not verify start of LTFS partition.");
            if (writing && (!compression_matches(d,compression) || !encryption_off(d)))
                return fail("Unexpected compression or encryption mode.");
        }
        if (!writing) {
            int amount=read_record(d);
            if (amount==MARK) n=0;
            else if (amount>0) n=(unsigned)amount;
            else return fail("Missing LTFS record or premature end of data.");
        }
        bool last=false;
        if (object==0) {
            if (n!=80 || memcmp(record,"VOL1",4) || memcmp(record+24,"LTFS",4))
                return fail("LTFS VOL1 record missing.");
        } else if (object==1 || object==3) {
            if (n) return fail("Expected an LTFS filemark.");
        } else if (object==2) {
            if (!n || n>65536) return fail("Unexpected LTFS label.");
        } else if (!index) {
            if (!n) index=true;
            else if (!p || (payload+=n)>10000067108864ULL) return fail("Unexpected payload.");
        } else if (n) {
            if ((index_size+=n)>MAX_INDEX) return fail("Oversized LTFS index.");
        } else {
            if (!index_size) return fail("Missing LTFS index.");
            last=true;
        }
        if (writing && !write_record(d,n)) return fail("Record or filemark write failed.");
        ++object;
        if (last) {
            if (!position(d,p,object)) return fail("Unexpected position at end of index.");
            // Save and return the final filemark, never the contents of a later generation.
            if (!writing && (read_record(d)!=END_DATA || !position(d,p,object)))
                return fail("Expected the last index to end at EOD.");
            ++completed;
            p=1-p;
            object=0;
            index_size=0;
            index=false;
        }
        if (!reply(writing?0:n)) return false;
    }
}

static Report session(Device d) {
    Report r=measure(d);
    const Report failure_report={.state=UNAVAILABLE};
    if (r.state!=READY || !r.known[MODE] || r.value[MODE]!=0x88 ||
        !r.known[PARTITIONS] || !r.known[FORMATTED] || r.value[FORMATTED]!=0x5e) {
        fail("No ready LTO-8 data cartridge.");
        return failure_report;
    }
    if (writing || check_only) {
        if (!check_blank(d,&r)) return failure_report;
        if (check_only) {
            fprintf(stderr,"Fresh media checks passed. Compression currently %s. Encryption off.\n",
                    original_dce?"on":"off");
            return r;
        }
    } else {
        uint8_t page[64];
        if (r.value[PARTITIONS]!=2 || !plain_blocks(d) || !mode_page(d,0x0f,page)) {
            fail("Expected two LTFS partitions and variable block mode.");
            return failure_report;
        }
    }
    bool ok=exchange(d);
    if (changed && !media_changed && !set_compression(d,original_dce))
        ok=fail("Unable to restore the prior drive compression setting.");
    return ok ? r : failure_report;
}

#ifndef TC_TRANSPORT_TEST
int main(int argc, char **argv) {
    if (argc!=3) return 2;
    signal(SIGPIPE,SIG_IGN);
    compression=!strcmp(argv[2],"write-hardware");
    writing=compression || !strcmp(argv[2],"write-off");
    check_only=!strcmp(argv[2],"check-blank");
    if (!writing && !check_only && strcmp(argv[2],"read")) return 2;
    Report result=with_unit(registry_id(argv[1]),session);
    if (result.state!=READY) {
        fail(result.state == BUSY ? "Drive busy. Wait for other tape operations to finish." :
             "Drive not available or operation interrupted.");
        return 1;
    }
    return check_only || reply(0) ? 0 : 1;
}
#else
// Test entry point has no path to a device.
#include <assert.h>

static struct {
    uint8_t flags;
    unsigned reads, selects;
    bool short_page, reject_select, ignore_select;
} observed;

static int task(Device d, uint8_t cdb[16], unsigned clen, uint8_t *bytes,
                unsigned size, bool out, unsigned seconds) {
    assert(!d && clen == 6);
    if (!out) {
        const uint8_t sense[6] = {0x1a, 0, 0x0f, 0, 64, 0};
        assert(!memcmp(cdb, sense, sizeof sense) && size == 64 && seconds == 60);
        const uint8_t page[28] = {27, 0x88, 0x10, 8, 0x5e,
                                  [12] = 0x0f, 14, observed.flags, 0x80};
        memcpy(bytes, page, sizeof page);
        ++observed.reads;
        return observed.short_page ? 27 : 28;
    }
    const uint8_t select[6] = {0x15, 0x10, 0, 0, 20, 0};
    assert(!memcmp(cdb, select, sizeof select) && size == 20 && seconds == 120);
    // MODE SELECT must change only DCE, retaining the buffered mode,
    // capability bit and decompression setting from the sensed page.
    const uint8_t body[20] = {0, 0, 0x10, 0, 0x0f, 14, observed.flags ^ 0x80, 0x80};
    assert(!memcmp(bytes, body, sizeof body));
    ++observed.selects;
    if (observed.reject_select) return -1;
    if (!observed.ignore_select) observed.flags = bytes[6];
    return 20;
}

static void declared_compression_is_verified_before_each_partition(void) {
    for (unsigned mode = 0; mode < 2; ++mode) {
        const bool enabled = mode != 0;
        memset(&observed, 0, sizeof observed);
        observed.flags = enabled ? 0x40 : 0xc0;
        assert(set_compression(NULL, enabled));
        assert(observed.reads == 2 && observed.selects == 1);
        assert(set_compression(NULL, enabled));
        assert(observed.reads == 3 && observed.selects == 1);
        // A changed mode after format must be set and read back again.
        observed.flags ^= 0x80;
        assert(set_compression(NULL, enabled));
        assert(observed.reads == 5 && observed.selects == 2);
        assert(compression_matches(NULL, enabled));
        // At partition start only a check is allowed. Drift must stop I/O.
        observed.flags ^= 0x80;
        assert(!compression_matches(NULL, enabled));
        assert(observed.selects == 2);
        observed.ignore_select = true;
        assert(!set_compression(NULL, enabled));
        assert(observed.selects == 3 && observed.reads == 9);
        observed.reject_select = true;
        assert(!set_compression(NULL, enabled));
        assert(observed.selects == 4 && observed.reads == 10);
        observed.short_page = true;
        assert(!set_compression(NULL, enabled));
        assert(!compression_matches(NULL, !enabled));
        observed.short_page = false;
        observed.flags &= ~0x40;
        assert(!set_compression(NULL, enabled));
        assert(observed.selects == 4);
    }
}

int main(void) {
    (void)session;
    declared_compression_is_verified_before_each_partition();
    Report r={.state=READY};
    set(&r,WP,0); set(&r,WORM,0); set(&r,TYPE,0); set(&r,DENSITY,0x5e);
    set(&r,PARTITIONS,1); set(&r,MAXIMUM,11444091); set(&r,REMAINING,11444091);
    assert(candidate(&r));
    const enum Key required[]={WP,WORM,TYPE,DENSITY,PARTITIONS,REMAINING,MAXIMUM};
    for (unsigned i=0;i<sizeof required/sizeof required[0];++i) {
        Report bad=r;
        bad.known[required[i]]=false;
        assert(!candidate(&bad));
        bad=r;
        ++bad.value[required[i]];
        assert(!candidate(&bad));
    }
    set(&r,LTFS,1);
    assert(!candidate(&r));
    uint8_t sizes[64]={[18]=0x19,[20]=0,230,0x2d,0x85};
    assert(partition_sizes(sizes));
    sizes[21]=99;
    assert(!partition_sizes(sizes));
    sizes[21]=230;
    sizes[22]=0x31;
    assert(!partition_sizes(sizes));
    return 0;
}
#endif
