class Holder {
    private static class Hidden {
    }

    static void m(Hidden... all) {
    }
}

public class InaccessibleComponent {
    static void call() {
        Holder.m(null);
        Holder.m(); // error: NJS0001
    }
}
