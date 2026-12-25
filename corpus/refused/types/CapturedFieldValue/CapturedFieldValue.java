import slots.Crate;

public class CapturedFieldValue {
    public static void main(String[] args) {
        Crate.consumer().value = 5;
        Crate.producer().value = 5; // error: NJS0001
    }
}
