import capture.Shelf;

public class ArgumentOfCapturedType {
    public static void main(String[] args) {
        Shelf.consumer().add(5);
        Shelf.producer().add(5); // error: NJS0001
    }
}
