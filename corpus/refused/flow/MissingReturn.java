public class MissingReturn {
    int run(boolean b) { if (b) return 1; } // error: NJS0001
}
