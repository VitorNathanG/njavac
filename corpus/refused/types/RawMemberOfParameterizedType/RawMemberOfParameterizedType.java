import createdraw.Shelf;

public class RawMemberOfParameterizedType {
    void run() {
        Object box = Shelf.ofTexts().new Box(); // error: NJS0001
    }
}
