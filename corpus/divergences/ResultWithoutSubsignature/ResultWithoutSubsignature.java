import preferred.Named;

public class ResultWithoutSubsignature {
    static void name() {
        Named.of().name("a"); // error: NJS0001
    }
}
