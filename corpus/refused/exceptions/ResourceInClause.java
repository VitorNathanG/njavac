class ClauseResource implements AutoCloseable {
    public void close() {
    }
}

public class ResourceInClause {
    public static void main(String[] args) {
        try (ClauseResource resource = new ClauseResource()) {
            System.out.println("open");
        } finally {
            resource.close(); // error: NJS0001
        }
    }
}
