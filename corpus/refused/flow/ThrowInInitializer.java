public class ThrowInInitializer {
    { // error: NJS0001
        throw new RuntimeException();
    }
}
