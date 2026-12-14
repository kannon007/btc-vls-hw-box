/* STM32H743VIT6 (LQFP-100, Cortex-M7 @ 480MHz) Memory Map
 * Reference: STMicroelectronics DS12110 / RM0433
 *
 * Flash: 2048 KB internal ECC Flash (Bank 1: 0x08000000 1MB, Bank 2: 0x08100000 1MB)
 *   - Full non-lowmemory secp256k1 precomputed tables occupy ~1,088 KiB in .rodata;
 *     the complete enforcing firmware fits cleanly inside internal 2048 KiB Flash (~1,995 KiB),
 *     leaving ~53 KiB free for a verified-boot copy-swap bootloader stub while A/B OTA
 *     signed staging slots live in external 8 MiB QSPI NOR Flash (W25Q64JV, 0x00200000..0x007FFFFF).
 *
 * SRAM: 1024 KB total (+ 4 KB VBAT Backup SRAM)
 *   - ITCM    : 0x00000000 ( 64 KB) - Zero-wait instruction RAM
 *   - DTCM    : 0x20000000 (128 KB) - Zero-wait stack, .data, .bss (CPU-only, no D2 DMA)
 *   - AXISRAM : 0x24000000 (512 KB) - Primary VLS dynamic heap pool A (504 KB)
 *   - SRAM12  : 0x30000000 (256 KB) - D2 SRAM1+SRAM2: Heap pool B (192 KB) + smoltcp TCP rings (32 KB)
 *   - SRAM3   : 0x30040000 ( 32 KB) - D2 SRAM3: ETH DMA descriptors & rings (MPU non-cacheable!)
 *   - SRAM4   : 0x38000000 ( 64 KB) - D3 SRAM4: USB2 OTG FS CDC-ACM lock-free SPSC ring buffers
 *   - BKPSRAM : 0x38800000 (  4 KB) - VBAT-backed SRAM: RTC monotonic floor watermark
 */

MEMORY
{
    FLASH   (rx)  : ORIGIN = 0x08000000, LENGTH = 2048K
    ITCM    (rx)  : ORIGIN = 0x00000000, LENGTH = 64K
    RAM     (rwx) : ORIGIN = 0x20000000, LENGTH = 128K
    AXISRAM (rwx) : ORIGIN = 0x24000000, LENGTH = 512K
    SRAM12  (rwx) : ORIGIN = 0x30000000, LENGTH = 256K
    SRAM3   (rwx) : ORIGIN = 0x30040000, LENGTH = 32K
    SRAM4   (rwx) : ORIGIN = 0x38000000, LENGTH = 64K
    BKPSRAM (rwx) : ORIGIN = 0x38800000, LENGTH = 4K
}

_stack_start = ORIGIN(RAM) + LENGTH(RAM);

SECTIONS
{
    .axisram (NOLOAD) : ALIGN(8)
    {
        *(.axisram .axisram.*);
    } > AXISRAM

    .sram12 (NOLOAD) : ALIGN(8)
    {
        *(.sram12 .sram12.*);
    } > SRAM12

    .sram3_eth (NOLOAD) : ALIGN(32)
    {
        *(.sram3_eth .sram3_eth.*);
    } > SRAM3

    .sram4_dma (NOLOAD) : ALIGN(32)
    {
        *(.sram4_dma .sram4_dma.*);
    } > SRAM4

    .bkpsram (NOLOAD) : ALIGN(8)
    {
        *(.bkpsram .bkpsram.*);
    } > BKPSRAM
} INSERT AFTER .got;
