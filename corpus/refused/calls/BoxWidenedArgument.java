public class BoxWidenedArgument {
    static void m(Long l) {
    }

    static void call() {
        m(1); // error: NJS0001
    }
}
