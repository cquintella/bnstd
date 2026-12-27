/* sqlite-vector includes <cpuid.h>, a header of GCC and Clang, on every x86
 * processor. For MSVC its code calls __cpuidex and _xgetbv, declared here. */
#include <intrin.h>
#include <immintrin.h>
