interface DefObjectProtected {
    default Object clone() { return null; } // error: NJS0001
    default void finalize() {}
}
