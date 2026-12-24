interface DefaultOfObject {
    default String toString() { // error: NJS0001
        return "";
    }
}
