interface StaticErasure extends java.util.concurrent.Delayed {
    static int compareTo(Object other) { return 1; } // error: NJS0001
}
