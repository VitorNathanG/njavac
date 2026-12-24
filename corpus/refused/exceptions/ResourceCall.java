class CallResource implements AutoCloseable {
    public void close() {
    }
}

public class ResourceCall {
    static CallResource open() {
        return new CallResource();
    }

    public static void main(String[] args) {
        try (open()) { // error: NJP0001
            System.out.println("open");
        }
    }
}
