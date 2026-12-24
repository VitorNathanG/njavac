public class StaticInitializer {
    static {
        if (true) {
            throw new Exception(); // error: NJS0001
        }
    }

    StaticInitializer() throws Exception {
    }
}
