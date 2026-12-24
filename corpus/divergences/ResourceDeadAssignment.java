class DeadAssignedResource implements AutoCloseable {
    public void close() {
    }
}

public class ResourceDeadAssignment {
    public static void main(String[] args) {
        DeadAssignedResource resource = new DeadAssignedResource();
        if (false) {
            resource = null;
        }
        try (resource) { // error: NJS0001
            System.out.println("block");
        }
    }
}
