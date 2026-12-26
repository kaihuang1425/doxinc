/** @file bad.h
 *  @brief Its struct never closes.
 */

/** Declared before the damage. */
int bad_before(int a);

/** A struct without its closing brace. */
struct bad_open {
    int first; /**< First member. */

/** Declared after the damage. */
int bad_after(int a);
