public class TryWithResources {
    static void run(AutoCloseable resource) throws Exception {
        try (resource) { // error: NJP1001
        }
    }
}
