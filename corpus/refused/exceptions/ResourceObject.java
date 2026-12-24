public class ResourceObject {
    public static void main(String[] args) {
        try (Object resource = null) { // error: NJS0001
            System.out.println("open");
        }
    }
}
