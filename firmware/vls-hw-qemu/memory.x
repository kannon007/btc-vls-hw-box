/* ARM MPS2-AN500 (Cortex-M7) Memory Map for QEMU (`qemu-system-arm -cpu cortex-m7 -machine mps2-an500`)
 *
 * Physical MPS2-AN500 ZBT SSRAM map:
 *   - 0x0000_0000 .. 0x003F_FFFF (4 MB): ZBT SSRAM1 (Code / Vector Table / Flash)
 *   - 0x2000_0000 .. 0x203F_FFFF (4 MB): ZBT SSRAM2+3 (Data / Stack / Heap)
 *
 * Logical STM32H743VIT6-faithful partitioning:
 *   - RAM         (0x2000_0000, 1024K): Strictly enforces STM32H743's exact 1 MiB internal SRAM budget
 *                                       (stack + .data + .bss + VLS dynamic heap).
 *   - EXT_STORAGE (0x2010_0000, 1024K): Simulates EXTERNAL SPI FRAM (128 KiB) + QSPI NOR (512 KiB)
 *                                       chips so external storage never contaminates MCU SRAM stats!
 */

MEMORY
{
    FLASH       (rx)  : ORIGIN = 0x00000000, LENGTH = 4096K
    RAM         (rwx) : ORIGIN = 0x20000000, LENGTH = 1024K
    EXT_STORAGE (rwx) : ORIGIN = 0x20100000, LENGTH = 3072K
}

_stack_start = ORIGIN(RAM) + LENGTH(RAM);

SECTIONS
{
    .ext_storage (NOLOAD) : ALIGN(8)
    {
        *(.ext_storage .ext_storage.*);
    } > EXT_STORAGE
} INSERT AFTER .got;
