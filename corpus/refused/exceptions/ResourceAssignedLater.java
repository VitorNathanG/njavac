class LaterResource implements AutoCloseable {
    public void close() {
    }
}

public class ResourceAssignedLater {
    public static void main(String[] args) {
        LaterResource resource = new LaterResource();
        try (resource) { // error: NJS0001
            System.out.println("open");
        }
        resource = null;
    }
}
