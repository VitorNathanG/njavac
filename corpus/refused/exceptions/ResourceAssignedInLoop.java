class LoopResource implements AutoCloseable {
    public void close() {
    }
}

public class ResourceAssignedInLoop {
    public static void main(String[] args) {
        LoopResource resource;
        for (int i = 0; i < 2; i++) {
            resource = new LoopResource();
            try (resource) { // error: NJS0001
                System.out.println(i);
            }
        }
    }
}
