public class ResourceUnreported {
    public static void main(String[] args) {
        try (AutoCloseable resource = null) { // error: NJS0001
            System.out.println("open");
        }
    }
}
