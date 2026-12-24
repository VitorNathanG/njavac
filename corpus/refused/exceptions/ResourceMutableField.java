class FieldResource implements AutoCloseable {
    public void close() {
    }
}

public class ResourceMutableField {
    static FieldResource resource = new FieldResource();

    public static void main(String[] args) {
        try (resource) { // error: NJS0001
            System.out.println("open");
        }
    }
}
