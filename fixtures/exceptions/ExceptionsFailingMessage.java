class Unreadable extends RuntimeException {
    public String getMessage() {
        throw new Unreadable();
    }
}

public class ExceptionsFailingMessage {
    public static void main(String[] args) {
        System.out.println("before");
        throw new Unreadable();
    }
}
