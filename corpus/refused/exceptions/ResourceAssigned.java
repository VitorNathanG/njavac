class AssignedResource implements AutoCloseable {
    public void close() {
    }
}

public class ResourceAssigned {
    public static void main(String[] args) {
        try (AssignedResource resource = new AssignedResource()) {
            resource = null; // error: NJS0001
        }
    }
}
