/* The header of sqlite-vector exports its entry point on Windows. In a static
 * library that makes the linker write a .lib and an .exp beside every program.
 * Each header the source includes comes first, and then the mark is empty. */
#include "fp16/fp16.h"
#include "sqlite3.h"
#include <ctype.h>
#include <float.h>
#include <limits.h>
#include <math.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define __declspec(mark)
#include "bn-sqlite-vector.c"
