// SPDX-License-Identifier: BSD-2-Clause
// Copyright © 2021 Billy Laws

#include <initializer_list>
#include <cstddef>
#include <cstdint>
#include <errno.h>
#include <sys/stat.h>
#include <sys/mman.h>
#include <fcntl.h>
#include <unistd.h>
#include <link.h>
#include <elf.h>
#include "elf_soname_patcher.h"

static bool in_bounds(uint64_t offset, uint64_t size, size_t libSize) {
    return offset <= libSize && size <= libSize - offset;
}

static bool read_fully(int fd, uint8_t *dst, size_t size) {
    while (size) {
        ssize_t n{read(fd, dst, size)};
        if (n < 0 && errno == EINTR)
            continue;
        if (n <= 0)
            return false;
        dst += n;
        size -= static_cast<size_t>(n);
    }
    return true;
}

static bool patch_mapped(const char *libPath, uint8_t *mappedLib, size_t libSize, const char *sonamePatch) {
    int libFd{open(libPath, O_RDONLY | O_CLOEXEC)};
    if (libFd < 0)
        return false;

    // Read lib elf into target file
    bool readOk{read_fully(libFd, mappedLib, libSize)};
    close(libFd);
    if (!readOk || !in_bounds(0, sizeof(ElfW(Ehdr)), libSize))
        return false;

    auto eHdr{reinterpret_cast<ElfW(Ehdr) *>(mappedLib)};
    if (eHdr->e_shentsize != sizeof(ElfW(Shdr)) ||
        !in_bounds(eHdr->e_shoff, static_cast<uint64_t>(eHdr->e_shnum) * sizeof(ElfW(Shdr)), libSize))
        return false;
    auto sHdrEntries{reinterpret_cast<ElfW(Shdr) *>(mappedLib + eHdr->e_shoff)};

    // Iterate over section headers to find the .dynamic section
    for (ElfW(Half) i{}; i < eHdr->e_shnum; i++) {
        auto &sHdr{sHdrEntries[i]};
        if (sHdr.sh_type == SHT_DYNAMIC) {
            if (sHdr.sh_entsize != sizeof(ElfW(Dyn)) || sHdr.sh_link >= eHdr->e_shnum ||
                !in_bounds(sHdr.sh_offset, sHdr.sh_size, libSize))
                return false;
            auto &strHdr{sHdrEntries[sHdr.sh_link]};
            if (!in_bounds(strHdr.sh_offset, strHdr.sh_size, libSize))
                return false;
            auto strTab{reinterpret_cast<char *>(mappedLib + strHdr.sh_offset)};
            auto dynHdrEntries{reinterpret_cast<ElfW(Dyn) *>(mappedLib + sHdr.sh_offset)};

            // Iterate over .dynamic entries to find DT_SONAME
            for (ElfW(Xword) k{}; k < (sHdr.sh_size / sHdr.sh_entsize); k++) {
                auto &dynHdrEntry{dynHdrEntries[k]};
                if (dynHdrEntry.d_tag == DT_SONAME) {
                    if (dynHdrEntry.d_un.d_val >= strHdr.sh_size)
                        return false;
                    char *soname{strTab + dynHdrEntry.d_un.d_val};
                    size_t sonameMax{static_cast<size_t>(strHdr.sh_size - dynHdrEntry.d_un.d_val)};

                    // Partially replace the old soname with the soname patch
                    size_t charIdx{};
                    for (; charIdx < sonameMax && soname[charIdx] != 0 && sonamePatch[charIdx] != 0; charIdx++)
                        soname[charIdx] = sonamePatch[charIdx];

                    return true;
                }
            }
        }
    }

    return false;
}

bool elf_soname_patch(const char *libPath, int targetFd, const char *sonamePatch) {
    struct stat libStat{};
    if (stat(libPath, &libStat) || libStat.st_size <= 0)
        return false;
    auto libSize{static_cast<size_t>(libStat.st_size)};

    if (ftruncate(targetFd, libStat.st_size) == -1)
        return false;

    // Map the memory so we can read our elf into it
    void *mapping{mmap(nullptr, libSize, PROT_READ | PROT_WRITE, MAP_SHARED, targetFd, 0)};
    if (mapping == MAP_FAILED)
        return false;

    bool patched{patch_mapped(libPath, static_cast<uint8_t *>(mapping), libSize, sonamePatch)};

    // The caller seals targetFd with F_SEAL_WRITE, which fails while a writable shared mapping exists
    if (munmap(mapping, libSize) != 0)
        return false;
    return patched;
}
