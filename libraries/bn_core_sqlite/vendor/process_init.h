/* Author: Carlos Quintella
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at http://mozilla.org/MPL/2.0/.
 */

/* The statically linked extension shares the dispatch table and qmutex
 * across connections. Publish them before any connection registers SQL
 * functions, and never write them again. The bundled SQLite supplies the
 * process-wide initialization lock (APP2); the vector index uses APP1. */
static int bn_vector_initialize_process(void) {
    static bool initialized = false;
    sqlite3_mutex *lock = sqlite3_mutex_alloc(SQLITE_MUTEX_STATIC_APP2);
    if (lock == NULL) return SQLITE_MISUSE;

    sqlite3_mutex_enter(lock);
    if (!initialized) {
        qmutex = sqlite3_mutex_alloc(SQLITE_MUTEX_STATIC_APP1);
        if (qmutex != NULL) {
            init_distance_functions(false);
            initialized = true;
        }
    }
    bool ready = initialized;
    sqlite3_mutex_leave(lock);
    return ready ? SQLITE_OK : SQLITE_MISUSE;
}
